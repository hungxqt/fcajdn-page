# Runbook: Release & Rollback

Matches design section 14.6 and section 16.3.3.

- **Backward-compatible (additive) schema changes** can run online using the **expand -> migrate -> contract** pattern via `deploy/release.sh` while existing `api` and `worker` containers drain cleanly during rolling recreation.
- **Non-backward-compatible / cutover transitions (`m20261301..m20261303`, `m20261305`, `m20261401_000001_attendee_applications`, `m20261501_000001_account_verification_and_ownership`, or any schema contraction)** MUST use **Stop-then-Migrate (`--maintenance`)**. `deploy/release.sh` automatically enforces `--maintenance` for M1–M3/M5 and `m20261401..m20261402`, and operators MUST also pass `--maintenance` explicitly for the v1.5 cutover (`m20261501` / `m20261502`, design `10.16` & `14.9`) so pre-v1.5 `api`/`worker`/`scheduler` binaries cannot issue unpurposed verification tokens, skip `email_ownership_verified_at` checks, or fail deserializing `AuthEmailKind::EmailOwnership`.

---

## 1. Standard Zero-Downtime Release (`deploy/release.sh`)

Use for application deploys and strictly additive migrations (for example, adding a nullable column or additive index such as `m20261306_000001_add_participation_user_event_index`):

```bash
./deploy/release.sh --env-file deploy/.env.prod.local --s3
# Or local/MinIO staging:
./deploy/release.sh --env-file deploy/.env.prod.local --local --minio
```

`deploy/release.sh` executes:
1. Build `event-platform:$sha` image and infra images (`postgres`, `proxy`).
2. Start backing services (`postgres`, optional `mailpit`, optional `minio`), generate proxy certs, and inspect DB migration state.
3. Verify `db migrate` safety (aborts if non-backward-compatible migrations are pending without `--maintenance`).
4. Run `migrate` as `app_owner`, bootstrap `loco_queue.pg_loco_queue` if cold DB, and run `db-grants` (`deploy/postgres/harden.sql`).
5. Run `doctor --environment production`.
6. Force-recreate `worker` (1 replica), then `api` (wait `/_readiness`), then `proxy`, and run `deploy/smoke.sh`.

### 1.0 Automated Release (GitHub Actions → ECR → SSM)

Pushes to `main` that change backend/frontend source deploy automatically after CI passes
(`.github/workflows/deploy.yml`). The pipeline runs the same `release.sh --no-build` on the host.
For `--maintenance`, rollback (`ref = <older SHA>`) or a forced deploy, use **Actions → Deploy → Run
workflow**. Full design: [`docs/CI_CD_PIPELINE.md`](../CI_CD_PIPELINE.md).

### 1.1 Pre-Built Image Deploy Without Server Source (`deploy/remote-deploy.sh`)

To deploy to a remote VM **without** pulling GitHub source code or compiling Rust/Node on the server:

```bash
# Option A: pass target flags directly
./deploy/remote-deploy.sh \
  --host <server-ip> --user ec2-user --key ./<key>.pem \
  --remote-dir fcajdn-page --env-file deploy/.env.prod \
  --minio [--maintenance]

# Option B: store non-secret host defaults in gitignored deploy/.env.remote.local
cp deploy/.env.remote.example deploy/.env.remote.local
./deploy/remote-deploy.sh --maintenance
```

`deploy/remote-deploy.sh` detects the server architecture (`linux/amd64` or `linux/arm64`), builds `event-platform:<sha>` locally via [`Dockerfile`](../../Dockerfile) (containing only compiled binary + embedded migrations/mailers + built SPA + `config/production.yaml`), syncs only runtime `deploy/` scripts and Compose files (never overwriting `.env*`, backups, or M5 artifacts), transfers the compressed image over SSH (`docker save | gzip | docker load`), and runs `deploy/release.sh --no-build --image-tag <sha>` on the server (including replaying `deploy/postgres/harden.sql`). Pass `--with-infra` only when `deploy/postgres/` or `deploy/nginx/` changes require rebuilding infra images.

---

## 2. Maintenance / Stop-then-Migrate Release (`--maintenance`)

Mandatory whenever applying `M1..M5` cutover steps, `m20261401_000001_attendee_applications` (v1.4 approval-based attendee registration, `V54`/`V56`), **v1.5 cutover (`m20261501_000001_account_verification_and_ownership`, `m20261502_000001_user_avatars`)**, or any destructive/renaming migration. Note: `m20261305_000001_contract_legacy_speaker` still triggers the M5 manifest gate when `events` is present and M5 has not yet run; once on v1.3, upgrading to v1.4/v1.5 skips `m5_gate` (while still requiring `--maintenance` on the command line for v1.5).

### 2.1 Pre-Release M5 Manifest & Legacy Archive (`deploy/m5_gate.sh`)

> **Q50 / V50 Non-Destructive Policy:** `m20261305_000001_contract_legacy_speaker` stays non-destructive (precheck only). Do **not** drop `events.speaker_id`, `speaker_applications`, or `speaker_profiles` unless Product/Ops formally sign off under **Q39** and a dedicated future contraction migration passes all M5 gates.

When `public.events` exists and `m20261305_000001_contract_legacy_speaker` has not yet been applied (or whenever `--m5-gate always` / `--m5-dir DIR` is passed), `deploy/release.sh` fails closed before `db migrate` unless M5 artifacts pass `deploy/m5_gate.sh verify`.

#### Path B (DB with existing v1.2/v1.3 rows):
1. Export immutable manifest (`id, pid, speaker_id` ordered by `id`, explicitly excluding mutable `events.status`) and legacy snapshots (`speaker_applications`, `speaker_profiles` `pg_dump` + CSVs + checksums):
   ```bash
   ./deploy/m5_gate.sh export --m5-dir deploy/artifacts/m5 --env-file deploy/.env.prod.local
   ```
2. Archive `deploy/artifacts/m5/` permanently as release artifacts (`speaker_id_manifest.csv`, `speaker_id_manifest.meta`, `legacy_speaker_tables.dump`, `.sha256`, `speaker_applications.csv`, `speaker_profiles.csv`, `legacy_tables.meta`).
3. Create `deploy/artifacts/m5/dispositions.csv` with header `event_id,disposition` covering **every** `id` in `speaker_id_manifest.csv` (exact 1-to-1 bijection, no extra or missing IDs). Allowed closed-set values only:
   - `backfilled`
   - `attendee_kept`
   - `draft_published`
   - `draft_deleted`
   - `not_assigned`
4. Verify locally (optional pre-flight before maintenance window):
   ```bash
   ./deploy/m5_gate.sh verify --m5-dir deploy/artifacts/m5 --env-file deploy/.env.prod.local
   ```

#### Path A (Explicit Clean DB — zero rows only):
Only when `events WHERE speaker_id IS NOT NULL`, `speaker_applications`, and `speaker_profiles` all have `0` rows:
```bash
./deploy/m5_gate.sh mark-clean-db --m5-dir deploy/artifacts/m5 --env-file deploy/.env.prod.local
```
`m5_gate.sh verify` rejects `option_a_clean_db.meta` immediately if the live database has any non-zero legacy row.

### 2.2 Execute Maintenance Window

```bash
./deploy/release.sh --maintenance --m5-dir deploy/artifacts/m5 --backup-dir deploy/backups --env-file deploy/.env.prod.local --s3
```

In `--maintenance` mode, `deploy/release.sh` enforces this strict fail-closed sequence:
1. **Build new images** (`event-platform:$sha`, `postgres`, `proxy`) before taking traffic down.
2. **Stop `api` and `worker` (including scheduler)** cleanly (`docker compose stop -t 45 api worker`), verify zero running `api`/`worker` containers remain.
3. **Verify connection drain via `pg_stat_activity`**: query live sessions in `current_database()` for `usename IN ('app_runtime', 'app_queue')` and fail closed if any connection remains after drain wait (`RELEASE_DRAIN_WAIT_SECS`, default `5s`).
4. **Take verified pre-migration `pg_dump` backup** (when `public.events` exists): creates `deploy/backups/pre-migrate-<UTC>-<sha>.dump` (`-Fc --no-owner --no-acl` as `app_owner`), validates non-empty `pg_restore -l` TOC contains `TABLE public events`, and writes `.sha256`.
5. **Run M5 Gate (`deploy/m5_gate.sh verify`)** immediately before `db migrate` (checks live DB `count(*)` + `md5(id:pid:speaker_id ORDER BY id)` against manifest, CSV integrity, closed-set dispositions, and legacy `pg_dump`/CSV checksums; ignores mutable `events.status` changes).
6. **Run `migrate` as `app_owner`** and apply **`db-grants`** (`deploy/postgres/harden.sql`).
7. **Run `doctor --environment production`**.
8. **Start `worker` (1 replica), then `api` (wait `/_readiness`), then `proxy`**, and run **`deploy/smoke.sh`**.

### 2.3 Staged Notification Migration Ordering (`m20261402`, V58)
For `m20261402_000001_attendee_notification_types` (which expands `ck_outbox_events_type` and `ck_email_notifications_type` for `attendee_application.received` and `attendee_application.reviewed`):
- In standard `--maintenance` v1.4 cutover, `m20261401` and `m20261402` run before `worker` starts, so only the new binary handles the new event types.
- If rolling out `m20261402` independently in an incremental deployment (`10.15`), always deploy workers that understand `attendee_application.*` **before** activating outbox inserts on `api`. If an older worker ever claims an unknown `event_type`, it fails that row cleanly with `last_error = 'unknown_event_type'` without losing data; upgrade `worker` and re-arm any such row per [`docs/runbooks/stuck-outbox.md`](./stuck-outbox.md).

### 2.4 v1.5 / v1.6 Maintenance Cutover, Feature Toggles & Email Ownership Policy Operations (`m20261501`–`m20261601`, design 7.14, 7.15, 10.16, 10.17, 13.6, 14.9, 14.10)

#### Stop-then-Migrate Cutover
Run `./deploy/release.sh --maintenance ...` so all pre-v1.5 `api`, `worker`, and scheduler containers drain cleanly before `m20261501_000001_account_verification_and_ownership`, `m20261502_000001_user_avatars`, and `m20261601_000001_email_ownership_policies` run:
1. **Token & generation invalidation at cutover (`m20261501`) & policy singleton (`m20261601`)**: `m20261501` atomically clears all pre-v1.5 `email_verification_token` / `email_verification_sent_at` (and bumps `email_verification_generation + 1`) and clears all legacy `reset_token` / `reset_sent_at` (and bumps `password_reset_generation + 1`) before adding `ck_users_verification_purpose`, `ck_users_ownership_request_tv`, and `ck_users_verification_token_requires_purpose`. Any pre-cutover verification or password-reset job still queued in `pg_loco_queue` becomes stale cleanly (`stale_or_ineligible`) when the new `worker` starts. Unverified users request a fresh link via `POST /api/v1/auth/resend-verification`. `m20261601` creates singleton table `email_ownership_policies` (no seed row is inserted by the migration: missing `id = 1` resolves to `(true, true)`, and `id = 1` is lazily inserted via `INSERT INTO email_ownership_policies (id) VALUES (1) ON CONFLICT (id) DO NOTHING` on the first Admin `PATCH`) and append-only `email_ownership_policy_audits` (note: do not toggle policies to `false` until all running `api` and `worker` instances are on v1.6).
2. **Hardened grants (`harden.sql`)**: `db-grants` / `deploy/postgres/harden.sql` revokes `UPDATE, DELETE` on `account_verification_audits` and `email_ownership_policy_audits`, and `DELETE` on `user_avatars` and `email_ownership_policies` from `app_runtime`.
3. **Proxy body limit & storage IAM**: `deploy/nginx/nginx.conf.template` adds `location = /api/v1/me/avatar` with `client_max_body_size 2162688` (`settings.avatars.max_body_bytes`, keeping `1m` server-wide) and `proxy_request_buffering on`. Ensure the app storage IAM policy grants `GetObject`/`PutObject`/`DeleteObject` on `arn:aws:s3:::<bucket>/avatars/*` alongside `submission-files/*` plus bucket `s3:ListBucket`. `config/production.yaml` enforces `Content-Security-Policy: ... img-src 'self' blob:; ...` (no public storage origin).
4. **Post-cutover verification**: Run `deploy/monitoring/queries.sql` Queries **12–13** and **15** (`0` integrity violations; Query **14** shows legacy unverified/unproven ownership distribution alongside effective policy flags) and run `api task avatar_cleanup` (`--profile tools`) as a sanity check.

#### Mutation Feature-Flag Toggles (Preferred Rollback Over Writer Downgrade)
If a v1.5/v1.6 mutation workflow needs to be halted after rollout, **disable the feature flag in `config/production.yaml` (or restore ownership policies to `(true, true)` via `/admin/settings` / `API-63`) and restart `worker` and `api`**, keeping v1.5/v1.6 binaries, readers, and cleanup active:
- `settings.avatars.enabled: false` — fails closed (`503`) on avatar upload/abandon/remove mutations (`POST/DELETE /api/v1/me/avatar*`), while keeping `GET /api/v1/users/{id}/avatar`, `UserView.avatar`, and `avatar_cleanup` / `avatar_cleanup mode:inventory` working for already-committed rows.
- `settings.account_verification.manual_enabled: false` — fails closed (`503`) on manual Admin verification (`POST /api/v1/admin/users/{id}/verify-account`, API-57), while preserving `email_ownership_verified_at` enforcement, API-58/59 ownership confirmation, `UserView.verification`, and `account_verification_audits` inspection.
- **Policy rollback (`v1.6`)**: Re-enabling `require_email_ownership_for_password_reset = true` and/or `require_email_ownership_for_event_emails = true` via `PATCH /api/v1/admin/settings/email-ownership` (`API-63`) takes effect immediately across all API instances and workers (re-checked under `users FOR UPDATE` / `recheck_and_render`), immediately invalidating unredeemed reset tokens of unproven users without restarting or downgrading binaries.

> **Important:** Never downgrade `api` or `worker` binaries back to pre-v1.5 after `m20261501` or any manual verification data exists (`design 14.9`), and never downgrade v1.6 to v1.5 while either global policy is `false` (`design 14.10`). Pre-v1.5 binaries ignore `email_ownership_verified_at`, `email_verification_purpose`, and `account_verification_audits`, and cannot handle `AuthEmailKind::EmailOwnership`.

#### Operational Policies (`Q63`, `Q65`, `Q66`, `v1.6 7.15`)
- **Event emails gate (`require_email_ownership_for_event_emails`, default `true`)**: When `true` (default), event-published fan-out (`OutboxDispatchWorker`) and transactional attendee notification emails (`SendEmailNotificationWorker`) require `email_ownership_verified_at IS NOT NULL`; verified users without ownership proof are skipped at dispatch with `skipped_reason = 'email_ownership_unproven'` and are **not** auto-replayed if ownership is confirmed or the setting is toggled to `false` later. When an active Admin sets this policy to `false` (`/admin/settings`, `API-63`), new fan-out batches and pending/new notifications deliver to `active`, `email_verified_at IS NOT NULL` accounts without requiring `email_ownership_verified_at` (without fabricating proof; `skipped` historical rows are not replayed; in-flight SMTP already past `recheck_and_render` cannot be recalled). In-app event registration and status APIs keep working normally in both modes.
- **Password reset gate (`require_email_ownership_for_password_reset`, default `true`) & `Q65` legacy accounts**: `m20261501` leaves `account_verification_method = NULL` and `email_ownership_verified_at = NULL` for pre-v1.5 verified accounts (no backfill). Those accounts keep logging in and using the app normally; the SPA prompts them to prove mailbox ownership via `POST /api/v1/me/email-ownership/requests` (`API-58`, requires current password) -> `${FRONTEND_URL}/me/email-ownership?token=...` -> `POST /api/v1/me/email-ownership/confirm` (`API-59`). When `require_email_ownership_for_password_reset = true` (default), self-service reset (`API-05/06`) requires `email_ownership_verified_at IS NOT NULL`. When an active Admin sets it to `false` (`API-63`), `active` accounts with `email_verified_at IS NOT NULL` can use `API-05/06` without `email_ownership_verified_at` (reset still never sets `email_verified_at` or `email_ownership_verified_at` or audits). **Security warning:** disabling this setting permits anyone controlling the registered mailbox of a manually verified or legacy account to reset its password (re-exposing `SEC-18`); voluntary `API-58/59` remains available.
- **Q66 (Assisted recovery without ownership proof)**: MVP intentionally exposes **no** Admin self-service password-recovery endpoint (`design 7.14`, `7.15`, `19.6`), and v1.6 does not expand `admin_manual` assisted recovery. Users without ownership proof who know their password use API-58/59; any future operator-assisted recovery SOP requires formal Product/Security/Ops approval, independent identity evidence beyond the unverified mailbox, second-person approval, secret-free audit logging, full credential rotation + `token_version + 1` + both verification/reset `generation + 1`, clearing challenge tokens, and leaving `email_ownership_verified_at = NULL` so the user completes API-58/59 afterward.

### 2.5 v1.9–v1.11 (Wave 1, Waitlist Fairness v1.10 & Wave 2) Maintenance Cutover, Scheduler & Feature Toggles (`m20261801`–`m2026200x`, design `14.13`–`14.15`)

1. **Mandatory `--maintenance` Stop-then-Migrate Cutover**:
   - Because `m20261801`–`m20261803` (`v1.9`), `m20261901`–`m20261902` (`v1.10` two-ledger capacity `CHECK`s + 2 notification types), and Wave 2 (`v1.11`, `m20262001+`: `pg_trgm` + `public.f_vn_fold`, `event_banners`, `users` `deactivated` & `pending_email`, `'revision_requested'`/`'revoked'` speaker statuses + 15 notification `CHECK` types, `admin_audit_logs`, and `speaker_submission_files.etag`) expand enum/check invariants and background worker vocabularies, always deploy via `./deploy/release.sh --maintenance` so pre-cutover `api` and `worker` containers drain cleanly before `migrate` and `db-grants` (`deploy/postgres/harden.sql`) run as `NOSUPERUSER` `app_owner`.
   - Rehearse live multi-container maintenance cutovers in staging/CI using `deploy/rehearsals/rehearse_v51_live_compose_maintenance.sh` (`V51`).
2. **Scheduler Verification (11 Jobs)**:
   - After startup, confirm `worker` runs all **11** scheduled jobs (`complete_past_events`, `outbox_sweep`, `auth_email_sweep`, `email_notification_sweep`, `submission_file_cleanup`, `avatar_cleanup`, `avatar_inventory_sweep`, `purge_history`, `enqueue_event_reminders` [`v1.9`], `reconcile_waitlist` [`v1.10`], and `event_banner_cleanup` [`v1.11`]).
3. **Operational Kill-Switches (Preferred Over Binary Downgrade)**:
   - `settings.event_banners.enabled: false` — fails closed (`503`) on `PUT/DELETE /api/v1/admin/events/{event_id}/banner` (`API-89..90`) while keeping existing banner reads (`API-91`) and `event_banner_cleanup` active.
   - `settings.admin_manual_email.enabled: false` — disables manual `[THỬ NGHIỆM]` test sends and manual dispatch (`API-104..106`) while keeping automated outbox/auth workers running.
   - `STORAGE_MISSING_OBJECT_AS_404=false` — toggles `settings.submission_files.missing_object_reported_as_not_found` without rebuilding the Docker image if deploying against external AWS S3 Policy B without `s3:ListBucket` (`V28`).

---

## 3. Rollback Procedure

## 4. Curated Registration Cutover

The curated-registration release includes an irreversible Phase 1 migration that clears event-domain data while preserving user accounts and `admin_audit_logs`, followed by a Phase 2 migration that removes the legacy waitlist, fallback, priority, and extra-slot schema. Run both migrations and the application release as one maintenance cutover. Do not deploy this branch to production until the integration PR is merged to `main` and the staging restore/migration rehearsal has passed.

Before the cutover, take and verify a database backup. After migration, run `check-registration-counters`; verify every event has `registered_count` equal to the number of registered attendee participations; verify no speaker has a live attendee participation; and inspect public event responses to confirm they contain no registration counts or room limits. Stop the rollout on any mismatch. This schema transition is forward-only; recover by restoring the pre-release backup and redeploying the matching prior application, not by running a down migration.

SeaORM migrations in this application are **forward-only**. Never run `db down` in production after M1–M3 (`event_participations`, backfill, role normalization + `token_version` increment), v1.4 (`m20261401` / `m20261402`), or v1.5 (`m20261501` / `m20261502`).

### 3.1 Code-Only Rollback or v1.5 Flag Toggle (No Incompatible Schema Change)
For v1.5 post-cutover incidents, **first disable the affected mutation toggle (`settings.avatars.enabled: false` and/or `settings.account_verification.manual_enabled: false`) per section 2.4** rather than rolling back binaries past `m20261501`. For patch-level rollbacks **within** the same schema generation (for example v1.5.1 -> v1.5.0):
1. Identify the previous working `event-platform:<prev_sha>` image tag.
2. Check out the matching commit or override the image tag, then recreate `worker`, `api`, and `proxy`:
   ```bash
   docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod.local up -d --no-deps --force-recreate worker api proxy
   ./deploy/smoke.sh "<BASE_URL>"
   ```

### 3.2 Failed Maintenance Migration / Schema Rollback
1. Keep `api` and `worker` stopped (`docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod.local stop api worker`).
2. Restore the pre-migration `.dump` created in step 2.2(4) (verify `.sha256` first!) following [`docs/runbooks/db-restore.md`](./db-restore.md) (`deploy/restore.sh`).
3. Re-deploy the previous application image, run `db-grants` and `doctor --environment production`, start `worker` + `api` + `proxy`, and verify `deploy/smoke.sh` plus `deploy/monitoring/queries.sql`.
