# Review: Workstream B (database + authentication), pass 1

Reviewed commit `6cb49ad` (`phase1 ws-B: ...`). The working tree has no uncommitted WS-B changes; only `review-a.*` are untracked. I checked it against the brief, PLAN.md sections 2.4 and 2.6 to 2.13, the section 3 file ownership, the B1 to B8 tasks, the WS-B acceptance criteria, and design sections 6.3, 19.2 (users), 7.2 to 7.11, 8.1, 8.3 and 8.4. I did not re-run the suites.

## Evidence checked

- **Migration** (`migration/src/m20261201_000001_extend_users.rs`). It has the 13 columns with the types and defaults from 6.3 and 19.2, plus `uq_users_pid`, all five `ck_users_*` CHECKs, the FK `ON DELETE SET NULL` and `ix_users_role_status`. `down()` drops them in reverse. The FK is named `fk_users_status_changed_by`, which the plan requires; the 19.2 DDL declares it inline and unnamed, and the notes record this. The entity was regenerated with all 13 fields.
- **Tokens** (`src/services/tokens.rs`). Tokens are 32 bytes from `OsRng`, encoded base64url without padding (43 chars), and stored as lowercase SHA-256 hex. `RawToken` has no Display or Serialize impl, and its Debug output is masked. This matches 2.7 and 7.5.
- **Identity** (`src/services/identity.rs`). I compared each rule with 2.8 and 7.2 to 7.11:
  - Register returns `None` when the email exists, and a `23505` unique violation is also treated as "exists". It inserts gen 1 with `requested_at` and no token. The Phase 5 comment is present.
  - Resend and forgot run under a `FOR UPDATE` lock with the 3 s lock timeout. Each checks cooldown, bumps the generation and clears the token and `sent_at`.
  - Verify does a hash lookup, then re-checks the hash and TTL on the locked row.
  - Login follows the 7.3 order. It verifies against the dummy hash for unknown emails and for locked accounts, and records failures with one atomic bound `UPDATE` that also sets `updated_at`.
  - Reset re-checks on the locked row. It bumps `token_version` and `password_reset_generation`, clears the token and the lock, and sets `email_verified_at` if it is NULL.
  - Change password returns `invalid_credentials` for a wrong current password without touching the lockout counter, and `same_as_current` when the new password equals the old one. It bumps both counters, clears the reset token and issues a new JWT.
  - `logout_all` runs `token_version + 1` and sets `updated_at`.
  - `suspend_in_tx` covers every field in the 2.8 list.
  - Enqueue happens after commit; a failure logs a warning with `user_pid` and is swallowed.
- **Extractors** (`src/extractors/current_user.rs`). They follow 2.4 and 7.4 in order: Loco `JWTWithUser`, then `tv` must be present, an integer and equal to `token_version` (else 401), then suspended gives 403, then the `Actor` is built. `OptionalUser` returns `None` only when there is no header. `RequireAdmin` returns 403 `forbidden` for non-admins.
- **API**. The ten routes #1 to #10 are under `/api/v1`, with the statuses and shapes from 8.3 and 8.4: 202 bodies are identical, `LoginResponse` has `token_type: "Bearer"` and `expires_in` from the config, `UserView` carries `pid` as `id` and RFC 3339 `Z` times with no secrets, and logout-all returns 204. The starter `/api/auth/*` and magic-link routes are removed and a test covers this. The magic-link mailer templates remain; WS-C owns deleting them.
- **Model** (`src/models/users.rs`). It provides the 2.6 finders, including both `FOR UPDATE` variants, `generate_jwt` with `tv`, and the `before_save` `updated_at` stamp (V3). The validator checks only `Set` values. The starter plaintext-token setters and magic-link methods are gone.
- **Worker stub** (`src/workers/auth_email.rs`). The types and payload are final, and `unique_key` is `auth:<kind>:<id>:<gen>`. In BackgroundQueue mode `enqueue_auth_email` calls `enqueue_unique` with priority from settings; otherwise it calls `perform_later`. Unit tests cover the exact JSON and the class name.
- **create_admin task**. It normalizes the email and returns `NotFound` for an unknown address. It logs and prints only the pid.
- **File ownership**. All touched files are inside B's ownership in section 3. `app.rs` changed only the routes and tasks hunks. The deletions match the section 3 list.
- **Tests**. These are present by name:
  - `tc_auth_01` to `tc_auth_05`, including the forgot and resend variants.
  - Verify single-use, reset counters, cooldown no-op, suspended forgot, `validation_failed` shape, `me` suspended 403, `same_as_current`, and new-token-works/old-token-fails.
  - CHECK, unique and FK tests, the V3 test, the JWT `tv` test, and the `create_admin` tests.
- **Recorded verification**. The commit message and `verification-notes.md` record these results:
  - fmt and clippy clean.
  - `cargo test --workspace`: 21 lib tests and 43 integration tests passed, 0 failed.
  - Migrate, down and migrate round-trip, with `\d users`.
  - `cargo loco routes` output.
  - Dev smoke run and a first V13 queue-row observation.
  - V3 resolved with source references and test names; V9 follow-up.

## Non-blocking observations (no action required for approval)

- The dummy Argon2 hash is computed lazily on the first unknown-email or locked login, on the async thread (`identity.rs` `dummy_hash`). This is a one-time cost and is acceptable.
- `From<DbErr>` still maps `55P03` to 500. This is recorded and assigned to WS-D (D1).
- Concurrency, stale-job and queue behaviour are untested here by design (WS-C and WS-D).

## Verdict

APPROVED. I found no blockers.
