# Close Open Security and Phase 6 Production Gates Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `install.ps1`, or `docs/superpowers/plans/2026-11-17-ticket-check-in.md` during planning.

**Goal:** Eliminate the residual post-`complete_upload` S3/MinIO object-overwrite window (`V26` / `R2` / `RR2`) in code via cryptographic/storage `ETag` pinning, harden the GitHub Actions CI/CD supply chain with immutable 40-character commit SHAs and a blocking Trivy container vulnerability gate (`SEC-13`) plus Compose env cleanup (`SEC-14`), and execute + record the remaining Phase 6 production sign-off gates (`V11`, `V51`, and `V27/V28/V35`).

**Architecture:**
1. **`V26` Closure (`speaker_submission_files.etag` Pinning & TOCTOU Fence):** Add nullable `etag VARCHAR(128)` to `speaker_submission_files` (`NOT VALID` + `VALIDATE CONSTRAINT` for zero-downtime migration compatibility with pre-existing rows). Extend `SubmissionStorage` in `src/services/submission_files.rs` to return `ObjectStat { content_length, etag }` from both `RawS3` (`opendal::Metadata`) and `Loco` (`loco_rs::storage::drivers::ListEntry`). In `complete_upload` (`API-27`), bracket `read_magic_prefix` between two `stat_object` calls (`stat_before` and `stat_after`), rejecting concurrent mid-verification overwrites (`etag_before != etag_after` or `len_before != len_after`) with `409 file_integrity_mismatch`, and persisting normalized `etag_after` on `pending → active` promotion. Before minting any presigned GET URL (`API-29` owner, `API-42` Admin, and Wave 1 Plan 2's `API-75` shared attendee slides), `stat_object` verifies `stat.content_length == file.size_bytes` and `stat.etag == file.etag`, failing closed with `409 file_integrity_mismatch` + structured `security_alert` log if the object was overwritten within the remaining `600s` presigned-PUT TTL. Extend `submission_file_cleanup` with opportunistic legacy `etag` backfill and `mode:audit` active-file verification.
2. **`SEC-13` & `SEC-14` Supply-Chain + Compose Hardening:** Pin every third-party `uses:` action in `.github/workflows/ci.yaml` (and `.github/workflows/deploy.yml`) to verified 40-character commit SHAs with version comments, enforce explicit job-level `permissions: contents: read` and `persist-credentials: false`, pin `cargo-audit`/`cargo-deny` tool versions, use `npm ci --ignore-scripts`, pin `Dockerfile`'s `node:22-bookworm-slim` digest + apply `apt-get upgrade -y` security updates in the `debian:12-slim` runtime stage, add `.github/dependabot.yml` (`github-actions`), add a `container-security` job scanning the built production image with post-incident `aquasecurity/trivy-action` (`CRITICAL,HIGH`, `exit-code: '1'`), and remove obsolete `FRONTEND_ORIGIN` declarations from `deploy/docker-compose.prod.yml`, `deploy/.env.prod.example`, and `.env.example`.
3. **Phase 6 Gate Closures (`V11`, `V51`, `V27/V28/V35`):** Upgrade `argon2id_release_timing` (`src/services/identity.rs`) to emit `p50`/`p95`/`max`/`mean` hash & verify latencies plus semaphore capacity metrics and record target-budget `--release` results (`V11`); add an isolated live multi-container Docker Compose rehearsal script `deploy/rehearsals/rehearse_v51_live_compose_maintenance.sh` proving real `api` + `worker` stop/drain, `app_owner` `migrate` + `db-grants`, loopback `/_ping` + `/_health` + `/_readiness` (`200`), external `403` (`SEC-04`), `/api/_health` JSON `404` (`V21`), and `deploy/smoke.sh` (`V51`); and execute the formal `V27/V28/V35` storage disposition & verification matrix (self-hosted MinIO vs external AWS S3 Policy A / Policy B) into `docs/verification/`.

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17, OpenDAL (`storage_aws_s3`), React 19 + TypeScript (error code mapping only), GitHub Actions, Docker Compose, Trivy. Zero new Rust crates, zero new npm packages, **zero new API IDs**.

**Spec:** Finding 12 in `docs/superpowers/2026-11-17-feature-recommendations.md`, `docs/security-review.md` (`SEC-13`, `SEC-14`, §5 `R2`/`RR2`/`V26`, §7), `docs/IMPLEMENTATION_BACKLOG_v1.3.md` (`BL-04`/`V35`, `BL-08`/`V51`, `BL-10`/`V27`/`V28`, `BL-15`/`V11`, `BL-17`/`V29`), `docs/CI_CD_PIPELINE.md`, `AGENTS.md`, and `.claude/skills/loco/SKILL.md`. All contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **Zero new API IDs:** Harden existing `API-26..29` (`src/controllers/speaker_submissions.rs`) and `API-42` (`src/controllers/admin_speaker_submissions.rs`) in place, and expose a shared helper for Wave 1 Plan 2 (`API-75`) without changing success response wire shapes.
- **“Generate, then edit.”** Generate the additive migration via `cargo loco generate migration add_etag_to_speaker_submission_files`, register at `// inject-above` in `migration/src/lib.rs`, run `cargo loco db migrate` and `cargo loco db entities`, and never hand-edit `src/models/_entities/`. Never modify already-applied migrations.
- **“Use the batteries.”** Reuse `opendal::Operator::stat` (`Metadata::etag`, `Metadata::content_length`), `loco_rs::storage::drivers::ListEntry` (`etag`, `content_length`), `SubmissionFileCleanup` (`cargo loco task submission_file_cleanup [mode:audit]`), and `deploy/release.sh`. Add zero Rust crates and zero npm packages.
- **“Fat model, slim controller.”** Place `normalize_etag`, `RejectionReason::FileIntegrityMismatch`, active-file audit queries, and legacy `etag` backfill updates on `src/models/speaker_submission_files.rs`; keep storage I/O orchestration in `src/services/submission_files.rs` and controllers thin.
- **Raw SQL & PostgreSQL least-privilege invariants:**
  1. Omit manual `BEGIN`/`COMMIT` inside SeaORM migrations; start `MigrationTrait::up` with `SET LOCAL lock_timeout = '5s';` and apply `ADD CONSTRAINT ... NOT VALID` followed by `VALIDATE CONSTRAINT`.
  2. Respect `NOSUPERUSER` `app_owner` (`deploy/postgres/roles.sql`) and `deploy/postgres/harden.sql` (`REVOKE DELETE ON ... speaker_submission_files FROM app_runtime;` is already enforced at line 7; `App::truncate` in `src/app.rs:171` already truncates `speaker_submission_files` before `speaker_submissions` — no new table is added).
- **Storage I/O lock discipline (`docs/SYSTEM_DESIGN.md` §5.6):** `stat_object`, `read_magic_prefix`, and `presign_get` **never** execute inside an open PostgreSQL transaction. Global lock order (`events → event_participations → speaker_submissions → speaker_submission_files → users`) stays unchanged.
- **Supply-chain safety (`SEC-13`):** Never pin `aquasecurity/trivy-action` to pre-`v0.35.0` tags (compromised in the March 2026 tag-poisoning incident); pin strictly to verified `v0.35.0+` full 40-char commit SHAs, and pin `dtolnay/rust-toolchain` strictly to a commit SHA on `dtolnay/rust-toolchain`'s `master` branch with explicit `with: toolchain: "1.95.0"` so GitHub never garbage-collects detached tag-branch commits.
- **Concurrent workspace file note:** Re-read `migration/src/lib.rs`, `src/errors.rs`, `frontend/src/lib/errors.ts`, and `src/app.rs` immediately before editing during execution so concurrent check-in (`API-70..72`) or modularization (Plan 13) changes are preserved cleanly.
- Future verification commands before completion: `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-17 against the live workspace. Recheck before implementation.

| Existing file | Verified current behavior |
|---|---|
| `migration/src/m20261304_000001_speaker_submission_files.rs` (lines 15–66) & `src/models/_entities/speaker_submission_files.rs` | Defines `speaker_submission_files` without an `etag` column. `ck_speaker_submission_files_active` checks `status <> 'active' OR (completed_at IS NOT NULL AND size_bytes IS NOT NULL)`; `ck_speaker_submission_files_rejection` requires `rejection_reason IS NOT NULL` when `status = 'rejected'` (open `varchar(64)`). |
| `src/models/speaker_submission_files.rs` (lines 96–130, 343–432) | Defines `RejectionReason` (`FileTooLarge`, `FileSizeMismatch`, `FileSignatureMismatch`, `FileMissing`) and cleanup helpers (`expire_abandoned_pending`, `soft_delete_expired_retention`, `claim_purge_batch`, `mark_objects_deleted`). |
| `src/services/submission_files.rs` (`SubmissionStorage`, lines 454–551; `complete_upload`, lines 796–1020; `presign_download_inner`, lines 1118–1190; `run_cleanup`, lines 1292–1369) | `stat_len` discards `meta.etag()` / `ListEntry.etag`. `complete_upload` (`API-27`) runs a single `stat_len` before `read_magic_prefix` (leaving a pre/post-read TOCTOU micro-window) and stores no `etag`. `presign_download_inner` (`API-29` author, `API-42` Admin; note `API-28` is `delete_file` in `src/controllers/speaker_submissions.rs:353`) mints `presign_get` URLs without re-`stat`ing S3/MinIO. `MockDriver::stat` (line 1733) and `spawn_mock_s3_server` (`"okpdf"`, line 1891) currently omit `etag`. |
| `src/tasks/submission_file_cleanup.rs` (lines 1–36) | Runs `submission_files::run_cleanup` with no CLI `vars` (`mode:audit` not yet supported, unlike `src/tasks/avatar_cleanup.rs` `mode:inventory`). |
| `.github/workflows/ci.yaml` (lines 1–131) & `.github/workflows/deploy.yml` (lines 1–212) | Uses mutable tags (`actions/checkout@v4`, `dtolnay/rust-toolchain@1.95.0`, `Swatinem/rust-cache@v2`, `actions/setup-node@v4`, `taiki-e/install-action@v2`), unpinned `tool: cargo-audit,cargo-deny`, plain `npm ci`, no `.github/dependabot.yml`, and no container image vulnerability scan job. `deploy.yml` triggers on `workflow_run` of `CI` (`conclusion == 'success'`). |
| `Dockerfile` (lines 10–47) | Digest-pins `rust:1.95.0-slim-bookworm@sha256:d74820...` and `debian:12-slim@sha256:734a72...`, but leaves `FROM node:22-bookworm-slim AS frontend` unpinned, runs `npm ci` without `--ignore-scripts`, and runs `apt-get install` without `apt-get upgrade -y`. |
| `deploy/docker-compose.prod.yml` (line 39), `deploy/.env.prod.example` (line 32), `.env.example` (line 29) | Retain obsolete `FRONTEND_ORIGIN` variable (`${FRONTEND_ORIGIN:?set FRONTEND_ORIGIN}` in `x-app-env`), even though API CORS is disabled and forbidden in production (`config/production.yaml`, `src/settings.rs::enforce_production`). |
| `src/services/identity.rs` (lines 111–136, 1196–1225) & `tests/services/auth_timing.rs` | `argon2_semaphore()` caps concurrent Argon2 calls at `(cores * 2).max(2)` with `5s` `503` timeout; `argon2id_release_timing` is `#[ignore]` (`ITERS = 10`, prints `min`/`median`/`max`/`mean`, no `p95` or `verify_password` breakdown yet). |
| `deploy/release.sh` (lines 185–296), `src/app.rs` (lines 79, 199–203), `deploy/nginx/nginx.conf.template` (lines 82–89), `deploy/rehearsals/test_m5_gate_and_release.sh` | `test_m5_gate_and_release.sh` tests `release.sh --maintenance` against real PG 17 with a stubbed `docker` CLI (`V51` live multi-container Compose transcript still open). Loco health routes are `/_ping`, `/_health`, and `/_readiness` (`200` on container loopback, `403` externally through nginx per `SEC-04`), while `/api/_ping` and `/api/_health` match `api_fallback_routes()` (`404` JSON `not_found`, `V21`). |

### Proposed technical defaults (for user review)

1. **Close `V26` in code rather than carrying `Risk Acceptance Proposed`:** Pin normalized `etag` on `speaker_submission_files` at `complete_upload` (`API-27`, with pre/post header-read TOCTOU check) and enforce `stat` `etag` + `size_bytes` equality before issuing every presigned GET URL (`API-29`, `API-42`, and future `API-75`), returning `409 file_integrity_mismatch`.
2. **Backward-compatible nullable `etag` column + strict runtime invariant + automatic backfill:** Keep `etag VARCHAR(128) NULL` in SQL so existing `active` rows migrate online without downtime, enforce `etag.is_some()` in Rust on 100% of new `complete_upload` promotions, and opportunistically backfill `etag` via `stat()` on legacy `active` rows (`etag IS NULL AND upload_expires_at < now()`) during `submission_file_cleanup` and post-expiry downloads.
3. **Blocking Trivy policy (`CRITICAL,HIGH`, `ignore-unfixed: false` + expiry-gated `.trivyignore.yaml`):** Fail CI on any `CRITICAL` or `HIGH` vulnerability in the production `Dockerfile` image (`vuln-type: os,library`), using `apt-get upgrade -y --no-install-recommends` in `Dockerfile` so fixed Debian security updates are applied automatically, and permitting `.trivyignore.yaml` entries **only** for documented upstream-unfixed Debian `will_not_fix` CVEs with a mandatory `expired_at` review date (<= 90 days).

---

## 2. Database and `V26` `ETag` integrity contracts

### 2.1. Additive schema migration (`add_etag_to_speaker_submission_files`)

```sql
SET LOCAL lock_timeout = '5s';

ALTER TABLE speaker_submission_files
  ADD COLUMN etag VARCHAR(128);

ALTER TABLE speaker_submission_files
  ADD CONSTRAINT ck_speaker_submission_files_etag_nonempty CHECK (
    etag IS NULL
    OR (
      char_length(btrim(etag)) BETWEEN 1 AND 128
      AND etag = btrim(etag)
    )
  ) NOT VALID;

ALTER TABLE speaker_submission_files
  VALIDATE CONSTRAINT ck_speaker_submission_files_etag_nonempty;
```

- `MigrationTrait::down` drops `ck_speaker_submission_files_etag_nonempty` and `COLUMN etag` (for dev/test symmetry only; production remains forward-only per `docs/runbooks/release.md` §3).
- No change required to `deploy/postgres/harden.sql` (`REVOKE DELETE ON ... speaker_submission_files FROM app_runtime;` already covers the table) or `App::truncate` (`src/app.rs:171`).

### 2.2. `ETag` normalization & `SubmissionStorage::stat_object`

1. **`speaker_submission_files::normalize_etag(raw: &str) -> Option<String>` (`src/models/speaker_submission_files.rs`):**
   - Trim ASCII whitespace; reject weak ETags (`starts_with("W/")` or `starts_with("w/")` → `None`, as S3/MinIO strong object `HeadObject` ETags are never weak).
   - Strip surrounding double quotes (`trim_matches('"').trim()`).
   - Reject empty strings, strings `> 128` chars, or strings containing control characters (`char::is_control`).
   - Return `Some(canonical_unquoted.to_string())` (e.g. `"\"d41d8cd98f00b204e9800998ecf8427e\""` → `"d41d8cd98f00b204e9800998ecf8427e"`).
2. **`ObjectStat` in `src/services/submission_files.rs`:**
   ```rust
   #[derive(Debug, Clone, PartialEq, Eq)]
   struct ObjectStat {
       content_length: Option<u64>,
       etag: Option<String>,
   }
   ```
   - Replace `SubmissionStorage::stat_len` with `SubmissionStorage::stat_object(&self, path: &Path) -> StorageResult<ObjectStat>`:
     - `Self::RawS3(op)`: `let meta = op.stat(&path.display().to_string()).await?;` → `ObjectStat { content_length: Some(meta.content_length()), etag: meta.etag().and_then(speaker_submission_files::normalize_etag) }`.
     - `Self::Loco(storage)`: `let entry = storage.stat(path).await?;` → `ObjectStat { content_length: entry.content_length, etag: entry.etag.as_deref().and_then(speaker_submission_files::normalize_etag) }`.
   - Update unit-test `MockDriver::stat` (`src/services/submission_files.rs:1724`) to compute deterministic SHA-256 hex `etag` from object bytes, and update `spawn_mock_s3_server` (`"okpdf"`, line 1891) to include `ETag: "0123456789abcdef0123456789abcdef"\r\n`.

### 2.3. TOCTOU-fenced `complete_upload` (`API-27`) & `AppError::FileIntegrityMismatch`

1. **New error & rejection variants:**
   - `RejectionReason::FileIntegrityMismatch` (`"file_integrity_mismatch"`) in `src/models/speaker_submission_files.rs`.
   - `AppError::FileIntegrityMismatch` in `src/errors.rs`:
     - HTTP status: `409 Conflict` (`StatusCode::CONFLICT`)
     - `code()`: `"file_integrity_mismatch"`
     - `description()`: `"Nội dung tệp trên kho lưu trữ đã thay đổi hoặc không toàn vẹn. Vui lòng tải lại tệp mới."`
     - `frontend/src/lib/errors.ts`: map `file_integrity_mismatch` to `'Tệp trên kho lưu trữ không khớp với bản đã xác minh. Vui lòng tải lại tệp mới.'` (note: `SlideUploader.tsx` already treats `409` as non-transient `verify_rejected`, clearing `pendingFileId`).
2. **Pre-read + Post-read `stat_object` fence in `complete_upload` (outside DB tx):**
   - **Step 2a (`stat_before`):** Call `storage.stat_object(object_path).await`. Validate `len_before == Some(declared_u64)` and `<= max_allowed_u64` (preserving existing `file_missing`, `file_too_large`, `file_size_mismatch` rejections). Require `etag_before = stat_before.etag.ok_or_else(|| AppError::Internal(...))?` (logging `storage_metadata_missing` if S3 returned no ETag).
   - **Step 2b (magic prefix read):** Call `storage.read_magic_prefix(object_path, actual_size_u64, MAX_MAGIC_BYTES).await` (for `RawS3`, optionally bind `.if_match(&format!("\"{etag_before}\""))` or rely on Step 2c across all drivers) and check `has_valid_magic_bytes(file_kind, &prefix)`.
   - **Step 2c (`stat_after` TOCTOU verification):** Immediately call `storage.stat_object(object_path).await` again:
     - If `stat_after` fails with `NotFound` or `stat_after.content_length != Some(actual_size_u64)` or `stat_after.etag.as_deref() != Some(etag_before.as_str())`:
       - Mark the `pending` row `rejected` (`rejection_reason = 'file_integrity_mismatch'`, `ended_at = now()`) via a new `reject_with_integrity_mismatch` path, emit `tracing::warn!(security_alert = "submission_file_toctou_overwrite", file_pid = %file.pid, etag_before = %etag_before, etag_after = ?stat_after.etag, ...)`, and return `Err(AppError::FileIntegrityMismatch)` (`409`)!
   - **Step 3 (DB promotion inside `begin_locking_tx`):** Persist `am.etag = Set(Some(etag_before))` alongside `am.status = Set("active")`, `am.size_bytes = Set(Some(verified_size_i64))`, `am.completed_at = Set(Some(now_fixed))`.

### 2.4. Pre-download `ETag` & size verification (`API-29`, `API-42`, `API-75`) + audit/backfill

1. **Shared helper `pub async fn verify_active_file_object_integrity(ctx: &AppContext, file: &speaker_submission_files::Model) -> Result<(), AppError>`:**
   - Called **outside any DB transaction** in `presign_download_inner` (`API-29` owner download, `API-42` Admin download, plus `/download` aliases) right before `ctx.storage.presign_get(...)`, and exported (`pub(crate)` / `pub`) so Wave 1 Plan 2 (`presign_shared_program_slide`, `API-75`) calls the exact same gate.
   - Calls `storage.stat_object(Path::new(&file.object_key)).await`:
     - `NotFound` → `tracing::error!(security_alert = "submission_file_integrity_mismatch", reason = "object_missing", file_pid = %file.pid, ...)` → `Err(AppError::FileIntegrityMismatch)` (`409`).
     - `PermissionDenied` → `log_permission_denied("stat_download", ...)` → `Err(AppError::StoragePermissionDenied(...))` (`503` + `Retry-After: 5`; update `controllers::admin_speaker_submissions::download_url` and `controllers::speaker_submissions::download_url` to route errors through `map_submission_file_err`).
     - `Transient` → `Err(AppError::ServiceUnavailable(...))` (`503`); `Other` → `Err(AppError::Internal(...))` (`500`).
   - Checks `stat.content_length.and_then(|n| i64::try_from(n).ok()) == file.size_bytes`: on mismatch, logs `security_alert = "submission_file_integrity_mismatch"` (`reason = "size_mismatch"`) and returns `Err(AppError::FileIntegrityMismatch)` (`409`).
   - Checks `file.etag`:
     - `Some(expected)` → if `stat.etag.as_deref() != Some(expected.as_str())`, logs `security_alert = "submission_file_integrity_mismatch"` (`reason = "etag_mismatch"`, `file_pid`, `submission_id`, `expected_etag`, `actual_etag`) and returns `Err(AppError::FileIntegrityMismatch)` (`409`). **No presigned GET URL is minted.**
     - `None` (legacy pre-migration `active` row): size check above still holds; if `Utc::now() > file.upload_expires_at.to_utc()` and `let Some(actual) = &stat.etag`, best-effort persist `speaker_submission_files::Model::backfill_etag_if_null(&ctx.db, file.id, actual).await`.
2. **Cleanup backfill & `mode:audit` (`submission_file_cleanup`):**
   - Extend `CleanupSummary` with `backfilled_etags: u64`, `audited_active_files: u64`, and `integrity_mismatches: u64`.
   - During every regular `run_cleanup` tick (every 10m): backfill up to `sf.cleanup_batch_size` legacy `active` rows where `etag IS NULL AND upload_expires_at < now()` via `stat_object` + `backfill_etag_if_null`.
   - When invoked with `cargo loco task submission_file_cleanup mode:audit` (`run_active_integrity_audit(ctx)`): iterate all `active` `speaker_submission_files` in keyset batches (`id > cursor ORDER BY id ASC LIMIT 100`), `stat_object` each key, verify `size_bytes` and `etag`, log `security_alert = "submission_file_integrity_mismatch"` on any discrepancy, and return non-zero task error if `integrity_mismatches > 0`.
   - Extend `SubmissionFileView` (`src/views/speaker_submissions.rs`)? **No** — keep `etag` internal to DB/logs so existing view key-set assertions (`owner_speaker_submission_view_exposes_participation_id_and_exact_keys`) remain 100% unchanged.

---

## 3. CI supply-chain hardening (`SEC-13`) and Compose hygiene (`SEC-14`)

### 3.1. Immutable 40-char SHA pinning & least privilege in `.github/workflows/ci.yaml` (and `deploy.yml`)

Every third-party action in `.github/workflows/ci.yaml` (and `.github/workflows/deploy.yml`) must be pinned to a full 40-character hexadecimal commit SHA verified at implementation time via `git ls-remote` / `gh api`, with a trailing `# vX.Y.Z` comment:

| Current reference in `ci.yaml` | Hardened replacement pattern | Notes |
|---|---|---|
| `actions/checkout@v4` (lines 19, 29, 43, 100, 125) | `actions/checkout@11bd71901bbe5b1630ceea73d27597364c9af683 # v4.2.2` + `with: persist-credentials: false` | Prevents `.git/config` token persistence during build/test steps. |
| `dtolnay/rust-toolchain@1.95.0` (lines 20, 30, 109, 126) | `dtolnay/rust-toolchain@<verified-40-char-master-sha> # master` + `with: toolchain: "1.95.0"` | **Critical:** `dtolnay/rust-toolchain` requires SHA pins to reside on `refs/heads/master` (never detached `@1.95.0` branch commits, which GitHub may GC) paired with `toolchain: "1.95.0"`. Resolve via `git ls-remote https://github.com/dtolnay/rust-toolchain.git refs/heads/master`. |
| `Swatinem/rust-cache@v2` (lines 33, 110) | `Swatinem/rust-cache@98c8021b550208e191a6a3145459bfc9fb29c4c0 # v2.8.0` | Immutable SHA pin. |
| `actions/setup-node@v4` (lines 44, 101) | `actions/setup-node@49933ea5288caeca8642d1e84afbd3f7d6820020 # v4.4.0` | Immutable SHA pin. |
| `taiki-e/install-action@v2` (line 127) | `taiki-e/install-action@d438492cf8a250514fa2d34b30bc3c0dc37c65ff # v2.87.8` + `with: tool: cargo-audit@0.21.2,cargo-deny@0.18.2` | Pins both the installer action SHA and exact binary versions (`SEC-13`). |
| `axllent/mailpit:v1.33.1` (line 72) & `postgres:17` (line 59) | Digest-pin `axllent/mailpit:v1.33.1@sha256:aef2aacc11f075ec0fb6874275ee4a421e688e11a96ebb296134d1735c7761ce` (matching `deploy/docker-compose.prod.yml:96`) and `postgres:17@sha256:<verified-digest>` | Eliminates mutable service image tags in CI. |
| `npm ci` (`ci.yaml` lines 49, 108; `Dockerfile` line 13) | `npm ci --ignore-scripts` | Prevents arbitrary lifecycle script execution from transitive npm packages (all frontend deps in `frontend/package.json` are pure JS/WASM or `optionalDependencies` prebuilds). |

- Also pin all 5 unique `uses:` actions in `.github/workflows/deploy.yml` (`actions/checkout`, `aws-actions/configure-aws-credentials`, `aws-actions/amazon-ecr-login`, `docker/setup-buildx-action`, `docker/build-push-action`) to verified 40-char commit SHAs.
- Add `.github/dependabot.yml` with `package-ecosystem: "github-actions"` (`directory: "/"`, `schedule.interval: "weekly"`) so GitHub automatically opens PRs updating 40-char SHAs + `# vX.Y.Z` comments.

### 3.2. `Dockerfile` hardening & `container-security` Trivy job

1. **`Dockerfile` updates (`lines 10, 13, 34-36`):**
   - Digest-pin `FROM node:22-bookworm-slim@sha256:<verified-multiarch-digest> AS frontend` and change `RUN npm ci` → `RUN npm ci --ignore-scripts`.
   - In the final `debian:12-slim@sha256:...` runtime stage, run `apt-get update && apt-get upgrade -y --no-install-recommends && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*` so fixed Debian security patches are applied inside the production image.
2. **New `container-security` job in `.github/workflows/ci.yaml`:**
   ```yaml
   container-security:
     name: Container security scan
     runs-on: ubuntu-latest
     permissions:
       contents: read
     steps:
       - uses: actions/checkout@11bd71901bbe5b1630ceea73d27597364c9af683 # v4.2.2
         with:
           persist-credentials: false
       - name: Build production Docker image
         run: >-
           docker build
           -t event-platform:ci-${{ github.sha }}
           --build-arg BUILD_SHA=${{ github.sha }}
           .
       - name: Scan production image with Trivy
         uses: aquasecurity/trivy-action@57a97c7e7821a5776cebc9bb87c984fa69cba8f1 # v0.35.0
         with:
           image-ref: event-platform:ci-${{ github.sha }}
           format: table
           exit-code: "1"
           ignore-unfixed: false
           vuln-type: os,library
           scanners: vuln,secret
           severity: CRITICAL,HIGH
           trivyignores: .trivyignore.yaml
   ```
   - Because `.github/workflows/deploy.yml` triggers on `workflow_run: workflows: [CI]` (`conclusion == 'success'`), a failing `container-security` scan automatically blocks production deployment to EC2 (`G3` in `docs/CI_CD_PIPELINE.md`).
   - Create `.trivyignore.yaml` (`vulnerabilities: []` by default, with header policy requiring security-owner rationale + `expired_at` <= 90 days if Debian ever marks an unpatched base package `will_not_fix`).

### 3.3. Compose & environment hygiene (`SEC-14` cleanup)

Remove unused `FRONTEND_ORIGIN` entries from:
- `deploy/docker-compose.prod.yml` (delete line 39: `FRONTEND_ORIGIN: ${FRONTEND_ORIGIN:?set FRONTEND_ORIGIN}` in `x-app-env`)
- `deploy/.env.prod.example` (delete line 32: `FRONTEND_ORIGIN=https://localhost:8443  # the only CORS origin (required)`)
- `.env.example` (delete line 29: `FRONTEND_ORIGIN=https://app.example.com   # CORS origin (required in production)`)
- Add static assertions in `tests/queue/db_roles.rs` (`compose_and_roles_sql_enforce_least_privilege_wiring`) verifying that neither `deploy/docker-compose.prod.yml` nor `deploy/.env.prod.example` contains `FRONTEND_ORIGIN`, and that every `uses:` line in `.github/workflows/ci.yaml` and `.github/workflows/deploy.yml` matches `@[0-9a-f]{40}(\s+#|$)`.

---

## 4. Phase 6 production verification gates (`V11`, `V51`, `V27/V28/V35`)

### 4.1. `V11` — Release-mode Argon2id benchmark & semaphore budget verification

1. **Test enhancement (`src/services/identity.rs:1196-1225`):**
   - Increase `ITERS` in `services::identity::tests::argon2id_release_timing` from `10` to `40` samples (after 1 warm-up) and measure **both** `hash::hash_password` and `hash::verify_password`.
   - Compute and print deterministic `min`, `p50` (median), `p95` (`samples[(ITERS * 95).div_ceil(100) - 1]`), `max`, and `mean` in milliseconds, alongside `available_parallelism`, `argon2_semaphore_permits = (cores * 2).max(2)`, and `peak_argon2_ram_mib = permits * 19` (never printing salts or hashes).
2. **Exact execution procedure:**
   - **Host `--release` benchmark + concurrency/503 suite:**
     ```bash
     cargo test --release --lib services::identity::tests::argon2id_release_timing -- --ignored --nocapture
     cargo test --release --test mod services::auth_timing -- --nocapture
     ```
   - **Target production vCPU/RAM budget verification** (matching `deploy/docker-compose.prod.yml` `API_MEM_LIMIT=768m` and EC2 `fcaj-dn` vCPU allocation, or directly on EC2 `fcaj-dn` / CPU-pinned container `--cpus="2.0" --memory="768m"`):
     - Confirm single-operation `p95 < 250 ms` (`design 7.6`), `peak_argon2_ram_mib` (`4 × 19 MiB = 76 MiB` on 2 vCPU) leaves `> 650 MiB` headroom inside `API_MEM_LIMIT=768m`, `pg_stat_activity` `idle in transaction == 0` while waiting for permits, and `503 service_unavailable` (`Retry-After: 1`) fires cleanly after `ARGON2_WAIT = 5s` saturation.
   - Record environment hardware, exact CLI output, `p50`/`p95`/`max` table, and pass verdict in `docs/verification/2026-11-17-v11-argon2id-release-benchmark.md`.

### 4.2. `V51` — Live multi-container Docker Compose `release.sh --maintenance` rehearsal

Create `deploy/rehearsals/rehearse_v51_live_compose_maintenance.sh` (`chmod +x`, tested by `bash -n` in `test_m5_gate_and_release.sh`):
1. **Isolation guarantees:** Uses `COMPOSE_PROJECT_NAME=event-platform-v51-rehearsal` (refuses to run if project name lacks `rehearsal`), temporary `.env.v51.rehearsal` with generated random secrets, `MAILER_HOST=mailpit`, `ALLOW_INSECURE_LOCAL_TRANSPORT=true`, `STORAGE_PROVIDER=minio`, isolated loopback ports (`PROXY_HTTPS_PORT=18443`, `PROXY_HTTP_PORT=18080`, `PROXY_MINIO_HTTPS_PORT=19443`, `MAILPIT_UI_PORT=28025`), and `trap 'compose down -v' EXIT`.
2. **Step-by-step automated rehearsal sequence:**
   - **Step 1 (Boot "previous" stack `v51-prev`):** Build production image `event-platform:v51-prev` + `postgres` + `proxy` images; run `deploy/m5_gate.sh mark-clean-db` on fresh rehearsal DB; run initial `deploy/release.sh --env-file "$env_file" --local --minio --no-build --image-tag v51-prev --base-url https://localhost:18443`. Assert `api`, `worker`, `proxy`, `minio`, `minio-proxy`, `mailpit`, and `postgres` are all running & healthy, and `pg_stat_activity` shows live `app_runtime` and `app_queue` sessions.
   - **Step 2 (Simulate pending migration for `v51-next`):** Tag `event-platform:v51-next` and delete the latest additive `seaql_migrations` version (`add_etag_to_speaker_submission_files` + drop `etag` column as `app_owner`) while `v51-prev` `api` + `worker` are still serving traffic and holding DB connections (also seeding 1 published event so `events_exists = t` triggers the pre-migration `pg_dump` backup path!).
   - **Step 3 (Run live `--maintenance` cutover):** Execute `deploy/release.sh --maintenance --no-build --image-tag v51-next --env-file "$env_file" --m5-dir "$m5_dir" --backup-dir "$backup_dir" --local --minio --base-url https://localhost:18443` while capturing the full transcript.
   - **Step 4 (Verify all `V51` post-conditions):**
     1. Transcript proves `2a/6` stopped `api` + `worker`, `2b/6` observed `0` active `app_runtime`/`app_queue` sessions in `pg_stat_activity`, `2c/6` wrote non-empty `.dump` + `.toc` (`TABLE public events`) + `.sha256`, `migrate` + `db-grants` ran as `NOSUPERUSER` `app_owner` (`speaker_submission_files.etag` restored, `has_table_privilege('app_runtime', 'speaker_submission_files', 'DELETE') = false`), and `3/6` `doctor --environment production` passed.
     2. Container inspection proves `api` (1 replica) and `worker` (1 replica) now run `event-platform:v51-next`.
     3. **Health & routing probes** (matching `src/app.rs` & `deploy/nginx/nginx.conf.template`):
        - Loopback inside `api` (`127.0.0.1:5150`) and inside `proxy` (`https://127.0.0.1`): `/_ping`, `/_health`, and `/_readiness` all return HTTP `200`.
        - External host via `https://localhost:18443`: `/_ping`, `/_health`, and `/_readiness` return HTTP `403` (`SEC-04`), while `/api/_health` and `/api/_ping` return HTTP `404` JSON `{"error":"not_found",...}` (`V21`, never SPA HTML).
        - `SMOKE_RUN_STORAGE_PROBE=1 deploy/smoke.sh https://localhost:18443` exits `0` (`SMOKE PASSED`, including `submission_file_cleanup` `probe: Ok` against TLS `minio-proxy`).
3. Save the recorded transcript and checklist to `docs/verification/2026-11-17-v51-live-compose-maintenance-rehearsal.md`.

### 4.3. `V27` / `V28` / `V35` — Storage production disposition & verification matrix

Document and execute the formal decision matrix in `docs/verification/2026-11-17-v27-v28-v35-storage-gate.md` + helper script `deploy/rehearsals/verify_storage_v27_v28_v35.sh`:

| Production Architecture Choice | IAM & Config Contract | Required Verification to Close `V27` / `V28` / `V35` |
|---|---|---|
| **Option M — Bundled Self-Hosted MinIO (`STORAGE_PROVIDER=minio`)** on EC2 `fcaj-dn` (`deploy/docker-compose.prod.yml --profile minio`, TLS via `minio-proxy:9443`) | `minio-init` creates private versioned bucket + scoped `event-platform-slides-rw` policy (`s3:ListBucket` on bucket; `s3:GetObject`/`PutObject`/`DeleteObject` on `submission-files/*` and `avatars/*`); `missing_object_reported_as_not_found: true`. | 1. Product/Ops sign-off confirming production uses `STORAGE_PROVIDER=minio` (closing external AWS S3 leg as N/A unless migrating later).<br>2. Live MinIO suite (`cargo test --test mod requests::submission_files` incl. `V26` `etag` tests, `minio_sts_policy_b_without_list_bucket_v28`, and `25 MiB` `minio_slow_put_spanning_expiry_and_grace_purge_behavior`) + `SMOKE_RUN_STORAGE_PROBE=1` over TLS `minio-proxy:9443`. |
| **Option S-A — External AWS S3 with `s3:ListBucket` (`STORAGE_PROVIDER=s3`, Policy A — Recommended for S3)** | Scoped IAM role/user with `s3:GetObject`, `s3:PutObject`, `s3:DeleteObject` on `arn:aws:s3:::<bucket>/submission-files/*` & `avatars/*` **plus** `s3:ListBucket` on `arn:aws:s3:::<bucket>` conditioned on `s3:prefix` `["submission-files/*", "avatars/*"]`; `missing_object_reported_as_not_found: true`. | Run `deploy/rehearsals/verify_storage_v27_v28_v35.sh` against staging AWS S3 bucket proving:<br>- **`V27`:** `RawS3` `stat_object` returns `404 NotFound` (`400 file_missing`) on absent key, `503` on bad/denied creds, and `probe_storage == ProbeOutcome::Ok`.<br>- **`V28`:** `s3:ListBucket` outside allowed prefixes is `403`; upload + `complete_upload` (`etag` persisted) + presigned GET + post-complete PUT overwrite rejection (`409 file_integrity_mismatch`) + `delete_object` all pass.<br>- **`V35`:** `25 MiB` (`26,214,400` bytes) WAN presigned `PUT` + `complete_upload` + `download-url` byte/ETag match succeed within `upload_url_ttl_seconds = 600` & `pending_upload_grace_seconds = 3600`. |
| **Option S-B — External AWS S3 WITHOUT `s3:ListBucket` (`STORAGE_PROVIDER=s3`, Policy B)** | Object CRUD on `submission-files/*` & `avatars/*` only (zero `s3:ListBucket`). **Mandatory config:** set `settings.submission_files.missing_object_reported_as_not_found: false` in `config/production.yaml` (via env interpolation `STORAGE_MISSING_OBJECT_AS_404=false`), because AWS S3 returns `403 AccessDenied` on `HeadObject` of missing keys without `s3:ListBucket`. | Run `verify_storage_v27_v28_v35.sh --policy-b` against staging AWS S3 proving `probe_storage == ProbeOutcome::Ok`, valid `25 MiB` upload/verify/download + `etag` guard succeed (`200`), un-uploaded `complete_upload` returns `503 Retry-After: 5` (`WARN storage_permission_denied`) pre-expiry and `409 upload_expired` post-expiry without calling S3. |

*(Note: Add env override `<%= get_env(name="STORAGE_MISSING_OBJECT_AS_404", default="true") %>` on `settings.submission_files.missing_object_reported_as_not_found` in `config/production.yaml` so switching between Option S-A and Option S-B never requires rebuilding the Docker image!)*

---

## 5. File and interface map

Paths below are planned changes for authorized execution; none are modified during planning.

| Action | Path | Responsibility |
|---|---|---|
| Create | `migration/src/m20261117_*_add_etag_to_speaker_submission_files.rs` | Additive `etag VARCHAR(128)` column + `ck_speaker_submission_files_etag_nonempty` (`NOT VALID` + `VALIDATE`). |
| Modify | `migration/src/lib.rs`, `src/models/_entities/speaker_submission_files.rs` | Register migration; regenerate entity via `cargo loco db entities`. |
| Modify | `src/models/speaker_submission_files.rs`, `src/errors.rs`, `frontend/src/lib/errors.ts` | Add `normalize_etag`, `RejectionReason::FileIntegrityMismatch`, `AppError::FileIntegrityMismatch` (`409`), legacy `etag` backfill & keyset active-file batch query, and Vietnamese UI error mapping. |
| Modify | `src/services/submission_files.rs`, `src/controllers/{speaker_submissions.rs, admin_speaker_submissions.rs}`, `src/tasks/submission_file_cleanup.rs` | Implement `ObjectStat`, pre/post `stat_object` TOCTOU fence + `etag` persistence in `complete_upload` (`API-27`), `verify_active_file_object_integrity` before `presign_get` (`API-29`, `API-42`, reusable by `API-75`), consistent `map_submission_file_err` on `download_url`, opportunistic `etag` backfill, and `submission_file_cleanup mode:audit`. |
| Modify | `deploy/monitoring/queries.sql`, `config/production.yaml` | Add `post_v26_active_without_etag` check to Query 8; allow `STORAGE_MISSING_OBJECT_AS_404` env override (default `true`) on `missing_object_reported_as_not_found`. |
| Modify / Create | `.github/workflows/{ci.yaml, deploy.yml}`, `.github/dependabot.yml`, `.trivyignore.yaml`, `Dockerfile` | Pin all actions to 40-char SHAs, `persist-credentials: false`, `npm ci --ignore-scripts`, `cargo-audit`/`cargo-deny` version pins, `node:22-bookworm-slim` digest pin + `apt-get upgrade -y`, and `container-security` Trivy scan job (`SEC-13`). |
| Modify | `deploy/docker-compose.prod.yml`, `deploy/.env.prod.example`, `.env.example`, `tests/queue/db_roles.rs` | Remove obsolete `FRONTEND_ORIGIN` (`SEC-14`) and enforce static CI SHA-pin + compose hygiene tests. |
| Modify / Create | `src/services/identity.rs`, `deploy/rehearsals/{rehearse_v51_live_compose_maintenance.sh, verify_storage_v27_v28_v35.sh, test_m5_gate_and_release.sh}`, `docs/verification/2026-11-17-{v11-argon2id-release-benchmark, v51-live-compose-maintenance-rehearsal, v27-v28-v35-storage-gate}.md`, `docs/{security-review.md, IMPLEMENTATION_BACKLOG_v1.3.md}` | Upgrade `argon2id_release_timing` (`p50`/`p95`/`max`), add live Compose `--maintenance` & S3 rehearsal scripts, record verification transcripts, and update security/backlog gate statuses. |

---

## 6. Implementation tasks

Each task is an independent red/green TDD slice. Do not execute until authorized.

### Task 1: `speaker_submission_files.etag` migration, model helpers, and `AppError::FileIntegrityMismatch`

**Files:**
- Create: `migration/src/m20261117_*_add_etag_to_speaker_submission_files.rs`, `tests/migration/tc_mig_v26_etag.rs`
- Modify: `migration/src/lib.rs`, `src/models/_entities/speaker_submission_files.rs`, `src/models/speaker_submission_files.rs`, `src/errors.rs`, `frontend/src/lib/errors.ts`, `tests/migration/mod.rs`

- [ ] **Step 1: Write failing unit & migration tests** for `speaker_submission_files::normalize_etag` (strips surrounding quotes, trims whitespace, rejects `""`, `"\"\""`, weak `W/"..."`, control chars, and `> 128` chars), `AppError::FileIntegrityMismatch` (`409 file_integrity_mismatch`), and DB `ck_speaker_submission_files_etag_nonempty` (`NULL` allowed for legacy/pending rows; `""`, `"   "`, and untrimmed `" abc "` rejected with SQLSTATE `23514`).
- [ ] **Step 2: Generate migration, apply §2.1 SQL, run `cargo loco db migrate` & `cargo loco db entities`, and implement `normalize_etag`, `RejectionReason::FileIntegrityMismatch`, `backfill_etag_if_null`, `list_active_batch_after_id`, `AppError::FileIntegrityMismatch`, and `frontend/src/lib/errors.ts` entry.**
- [ ] **Step 3: Run `cargo test tc_mig_v26_etag` and `cargo test --lib`**, confirming green.

### Task 2: Close `V26` in `submission_files.rs` (`complete_upload` TOCTOU fence, pre-download `etag` guard, and `mode:audit`)

**Files:**
- Modify: `src/services/submission_files.rs`, `src/controllers/{speaker_submissions.rs, admin_speaker_submissions.rs}`, `src/tasks/submission_file_cleanup.rs`, `deploy/monitoring/queries.sql`, `tests/requests/submission_files.rs`

- [ ] **Step 1: Write failing unit & live MinIO integration tests (`src/services/submission_files.rs` & `tests/requests/submission_files.rs`):**
  1. `complete_upload` (`API-27`) persists normalized non-null `etag` on `speaker_submission_files` for both PDF and PPTX uploads on live MinIO, and fails closed (`500`) if a mock driver returns `etag: None`.
  2. **TOCTOU mid-verification overwrite test:** custom/fault-injecting `StoreDriver` mutates the object bytes/`etag` between `stat_before` and `stat_after` during `complete_upload` → returns `409 file_integrity_mismatch`, transitions row to `rejected` (`rejection_reason = 'file_integrity_mismatch'`), and never promotes to `active`.
  3. **Post-`complete_upload` PUT overwrite test (`V26` core proof on live MinIO):** speaker initializes upload (`600s` PUT URL), uploads valid PDF (`E1`), calls `complete_upload` (`200 active`, `etag == E1`), then reuses the **same still-valid presigned PUT URL** to overwrite `submission-files/<pid>` with different same-length or different-length bytes (`E2`) → **both** owner `API-29` and Admin `API-42` `download-url` endpoints return `409 file_integrity_mismatch`, emit `security_alert = "submission_file_integrity_mismatch"`, and return **no** presigned GET URL!
  4. **Legacy `etag IS NULL` compatibility & backfill test:** an `active` row with `etag = NULL` and `upload_expires_at < now()` still verifies `size_bytes`, succeeds on `download-url`, and gets its `etag` backfilled automatically by `download-url` or `run_cleanup`.
  5. **`submission_file_cleanup mode:audit` test:** flags an overwritten MinIO object (`integrity_mismatches == 1`) and returns task error while clean objects pass (`integrity_mismatches == 0`).
- [ ] **Step 2: Implement `ObjectStat`, `stat_object`, `complete_upload` pre/post `stat` TOCTOU fence, `verify_active_file_object_integrity`, controller `map_submission_file_err` wiring, `run_cleanup` backfill, `mode:audit` task support, and Query 8 update in `deploy/monitoring/queries.sql`.**
- [ ] **Step 3: Run `cargo test --lib submission_files`, `cargo test --test mod requests::submission_files`, and `npm.cmd --prefix frontend test`**, confirming 100% green.

### Task 3: Close `SEC-13` (CI SHA pinning, `Dockerfile` & `npm ci --ignore-scripts`, Trivy scan, Dependabot) and `SEC-14` (`FRONTEND_ORIGIN`)

**Files:**
- Create: `.github/dependabot.yml`, `.trivyignore.yaml`
- Modify: `.github/workflows/{ci.yaml, deploy.yml}`, `Dockerfile`, `deploy/docker-compose.prod.yml`, `deploy/.env.prod.example`, `.env.example`, `config/production.yaml`, `tests/queue/db_roles.rs`

- [ ] **Step 1: Add failing static policy assertions in `tests/queue/db_roles.rs`** asserting:
  - Every `uses:` line across `.github/workflows/ci.yaml` and `.github/workflows/deploy.yml` pins a full 40-char lowercase hex SHA (`@[0-9a-f]{40}`) with a `#` version comment, and `ci.yaml` defines job `container-security` invoking `aquasecurity/trivy-action@` with `exit-code: "1"` and `CRITICAL,HIGH`.
  - Neither `deploy/docker-compose.prod.yml`, `deploy/.env.prod.example`, nor `.env.example` references `FRONTEND_ORIGIN`.
  - `Dockerfile` digest-pins all three `FROM` stages (`@sha256:`) and uses `npm ci --ignore-scripts`.
- [ ] **Step 2: Resolve & verify live 40-char commit SHAs and image digests (`git ls-remote` / `docker buildx imagetools inspect`), update `.github/workflows/{ci.yaml, deploy.yml}`, `Dockerfile`, `.github/dependabot.yml`, `.trivyignore.yaml`, `config/production.yaml` (`STORAGE_MISSING_OBJECT_AS_404`), and remove `FRONTEND_ORIGIN` from compose/env templates.**
- [ ] **Step 3: Verify locally:** run `cargo test --test mod queue::db_roles`, test `npm.cmd --prefix frontend ci --ignore-scripts && npm.cmd --prefix frontend run build`, build `docker build -t event-platform:sec13-check .`, and run Trivy against `event-platform:sec13-check` (`exit 0` with zero unapproved `HIGH`/`CRITICAL` findings).

### Task 4: Execute & record `V11` (`--release` Argon2id timing) and `V51` (live multi-container Compose `--maintenance` rehearsal)

**Files:**
- Create: `deploy/rehearsals/rehearse_v51_live_compose_maintenance.sh`, `docs/verification/2026-11-17-v11-argon2id-release-benchmark.md`, `docs/verification/2026-11-17-v51-live-compose-maintenance-rehearsal.md`
- Modify: `src/services/identity.rs`, `deploy/rehearsals/test_m5_gate_and_release.sh`

- [ ] **Step 1: Upgrade `services::identity::tests::argon2id_release_timing` (`src/services/identity.rs`)** to 40 iterations reporting `min`/`p50`/`p95`/`max`/`mean` for both `hash_password` and `verify_password` plus semaphore permit/RAM metrics.
- [ ] **Step 2: Execute `cargo test --release --lib services::identity::tests::argon2id_release_timing -- --ignored --nocapture` and `cargo test --release --test mod services::auth_timing -- --nocapture`** (plus `--cpus="2.0" --memory="768m"` target-budget container check) and record verbatim metrics in `docs/verification/2026-11-17-v11-argon2id-release-benchmark.md`.
- [ ] **Step 3: Implement `deploy/rehearsals/rehearse_v51_live_compose_maintenance.sh` (registered in `bash -n` check of `test_m5_gate_and_release.sh`), execute it against live Docker Engine**, verify every `V51` stop/drain/backup/migrate/grants/health/smoke assertion exits `0` with full cleanup (`down -v`), and record the transcript in `docs/verification/2026-11-17-v51-live-compose-maintenance-rehearsal.md`.

### Task 5: Close `V27` / `V28` / `V35` storage gate, sync security/backlog docs, and run full verification suite

**Files:**
- Create: `deploy/rehearsals/verify_storage_v27_v28_v35.sh`, `docs/verification/2026-11-17-v27-v28-v35-storage-gate.md`
- Modify: `docs/security-review.md`, `docs/IMPLEMENTATION_BACKLOG_v1.3.md`

- [ ] **Step 1: Implement `deploy/rehearsals/verify_storage_v27_v28_v35.sh`** supporting both `--minio` (TLS `minio-proxy:9443`) and `--s3` / `--policy-b` (live staging AWS S3), exercising `probe_storage`, `RawS3` 404/403 error classification (`V27`/`V28`), `25 MiB` upload + `etag` persistence (`V35`), and post-complete PUT overwrite blocking (`V26`).
- [ ] **Step 2: Execute the selected production storage track (`Option M` MinIO or `Option S-A`/`S-B` AWS S3), record evidence in `docs/verification/2026-11-17-v27-v28-v35-storage-gate.md`, and update `docs/security-review.md` & `docs/IMPLEMENTATION_BACKLOG_v1.3.md`** to mark `V26`, `SEC-13`, `SEC-14` note, `V11`, `V51`, and `V27/V28/V35` closed with links to `docs/verification/*.md`.
- [ ] **Step 3: Run full repository verification gates:**
  - `cargo fmt --all -- --check`
  - `cargo clippy --all-targets -- -D warnings`
  - `cargo test`
  - `bash deploy/rehearsals/test_m5_gate_and_release.sh`
  - `npm.cmd --prefix frontend run lint`
  - `npm.cmd --prefix frontend test`
  - `npm.cmd --prefix frontend run build`

---

## 7. Completion criteria & review questions for user

Before authorizing implementation, please confirm these three decisions:

1. **Production Object Storage Track (`V27` / `V28` / `V35`):** Will production on EC2 `fcaj-dn` run **Option M** (bundled self-hosted MinIO via `STORAGE_PROVIDER=minio` + `minio-proxy:9443`, allowing us to close the external AWS S3 leg via formal MinIO production disposition) or **Option S-A / S-B** (external AWS S3 `STORAGE_PROVIDER=s3`, in which case we will run `verify_storage_v27_v28_v35.sh` against your staging S3 bucket using Policy A with `s3:ListBucket` or Policy B with `STORAGE_MISSING_OBJECT_AS_404=false`)?
2. **`V26` Tampered Download Response (`409 file_integrity_mismatch`):** When pre-download `stat` detects that an active slide object's `etag` or `size_bytes` changed after `complete_upload`, returning `409 Conflict` (`error: "file_integrity_mismatch"`) + logging a high-priority `security_alert` immediately blocks serving the overwritten bytes to Admins/attendees while keeping `GET .../download-url` side-effect-free on the DB. Confirm `409 file_integrity_mismatch` (or prefer automatically transitioning the tampered DB row to `rejected` as well)?
3. **Trivy `ignore-unfixed` Policy (`SEC-13`):** Confirm `ignore-unfixed: false` with an explicit, expiry-gated `.trivyignore.yaml` (requiring security-owner sign-off + <= 90-day expiry if Debian `bookworm-slim` ever carries an upstream `will_not_fix` CVE) over `ignore-unfixed: true`?
