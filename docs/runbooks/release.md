# Runbook: Release & Rollback

Matches design section 14.6 and section 16.3.3.

- **Backward-compatible (additive) schema changes** can run online using the **expand -> migrate -> contract** pattern via `deploy/release.sh` while existing `api` and `worker` containers drain cleanly during rolling recreation.
- **Non-backward-compatible / cutover transitions (`m20261301..m20261303`, `m20261305`, `m20261401_000001_attendee_applications`, `m20261501_000001_account_verification_and_ownership`, the curated-registration pair `m20261120_123145_curated_registration_phase1` and `m20261122_141653_curated_registration_phase2_contract`, or any schema contraction)** MUST use **Stop-then-Migrate (`--maintenance`)**. `deploy/release.sh` automatically enforces `--maintenance` (fails closed without it) for M1–M3/M5, `m20261401..m20261402` and **both curated-registration migration ids**, and operators MUST also pass `--maintenance` explicitly for the v1.5 cutover (`m20261501` / `m20261502`, design `10.16` & `14.9`) so pre-v1.5 `api`/`worker`/`scheduler` binaries cannot issue unpurposed verification tokens, skip `email_ownership_verified_at` checks, or fail deserializing `AuthEmailKind::EmailOwnership`.

---

## 1. Standard Zero-Downtime Release (`deploy/release.sh`)

Use for application deploys and strictly additive migrations (for example, adding a nullable column or additive index such as `m20261306_000001_add_participation_user_event_index` or `m20261124_235900_add_auth_attempt_correlation`, keeping existing frontends/backends compatible across rolling restarts via `GET /api/v1/auth/bootstrap` and its `404`/`405` fallback to `/me` + `/auth/csrf`):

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

### 1.0 Automated Release (GitHub Actions → Docker Hub → Self-Hosted Runner)

Pushes to `main` that change backend/frontend source deploy automatically after Pull Request CI passes
(`.github/workflows/deploy.yml`). The workflow builds and pushes `tqhung0105/fcajdn-page:<sha12>`
on a GitHub-hosted runner, then pulls by exact `sha256` digest on the production self-hosted runner
and runs inline Compose migration, grant hardening, `doctor`, rolling restart, readiness, and smoke
steps directly against the existing `event-platform-prod` stack.
For `--maintenance`, rollback (`ref = <older SHA>`) or a forced deploy, use **Actions → Deploy → Run
workflow**. Full design: [`docs/CI_CD_PIPELINE.md`](../CI_CD_PIPELINE.md).

> **Curated-registration warning.** Merging the curated-registration work into `main` starts `ci.yaml` on the PR and then, automatically, `deploy.yml` on `main`. The automatic run sets `maintenance = false`, so `deploy.yml` **fails closed** on a production database that already has `events` and still lacks `m20261120_123145_curated_registration_phase1` or `m20261122_141653_curated_registration_phase2_contract` (it exits with `FAILED CLOSED: non-backward-compatible migration(s) pending` before anything is stopped or migrated; the old release keeps serving traffic, and only an unused image remains in Docker Hub). The production cutover is therefore **manual**: follow section 4 below and `docs/improvements/curated-registration/release-checklist.md`.

### 1.1 Manual Workstation Pre-Built Image Deploy (`deploy/remote-deploy.sh`)

To deploy manually from a workstation over SSH **without** pulling GitHub source code or compiling Rust/Node on the server:

```bash
# Option A: pass target flags directly
./deploy/remote-deploy.sh \
  --host <server-host-or-ip> --user deploy --key ./your-key.pem \
  --remote-dir fcajdn-page --env-file deploy/.env.prod \
  --minio [--maintenance]

# Interactive operator shell for env updates (`~/fcajdn-page/deploy/.env.prod`, mode 0600) or debugging:
ssh -i your-key.pem deploy@<server-host-or-ip>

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

### 2.5 v1.9–v1.11 (Wave 1 & Wave 2) Maintenance Cutover, Scheduler & Feature Toggles (`m20261801`–`m2026200x`, design `14.13`–`14.15`)

1. **Mandatory `--maintenance` Stop-then-Migrate Cutover**:
   - Because `m20261801`–`m20261803` (`v1.9`), and Wave 2 (`v1.11`, `m20262001+`: `pg_trgm` + `public.f_vn_fold`, `event_banners`, `users` `deactivated` & `pending_email`, `'revision_requested'`/`'revoked'` speaker statuses + 15 notification `CHECK` types, `admin_audit_logs`, and `speaker_submission_files.etag`) expand enum/check invariants and background worker vocabularies, always deploy via `./deploy/release.sh --maintenance` so pre-cutover `api` and `worker` containers drain cleanly before `migrate` and `db-grants` (`deploy/postgres/harden.sql`) run as `NOSUPERUSER` `app_owner`.
   - Rehearse live multi-container maintenance cutovers in staging/CI using `deploy/rehearsals/rehearse_v51_live_compose_maintenance.sh` (`V51`).
2. **Scheduler Verification (11 Jobs)**:
   - After startup, confirm `worker` runs all **11** scheduled jobs of `config/production.yaml`: `complete_past_events`, `enqueue_event_reminders`, `enqueue_finalize_reminders` (curated), `outbox_sweep`, `auth_email_sweep`, `email_notification_sweep`, `submission_file_cleanup`, `avatar_cleanup`, `event_banner_cleanup`, `avatar_inventory_sweep`, and `purge_history`. There is no `reconcile_waitlist` job any more.
3. **Operational Kill-Switches (Preferred Over Binary Downgrade)**:
   - `settings.event_banners.enabled: false` — fails closed (`503`) on `PUT/DELETE /api/v1/admin/events/{event_id}/banner` (`API-89..90`) while keeping existing banner reads (`API-91`) and `event_banner_cleanup` active.
   - `settings.admin_manual_email.enabled: false` — disables manual `[TEST]` test sends and manual dispatch (`API-104..106`) while keeping automated outbox/auth workers running.
   - `STORAGE_MISSING_OBJECT_AS_404=false` — toggles `settings.submission_files.missing_object_reported_as_not_found` without rebuilding the Docker image if deploying against external AWS S3 Policy B without `s3:ListBucket` (`V28`).

---

## 3. Rollback Procedure

SeaORM migrations in this application are **forward-only**. Never run `db down` in production after M1–M3 (`event_participations`, backfill, role normalization + `token_version` increment), v1.4 (`m20261401` / `m20261402`), v1.5 (`m20261501` / `m20261502`), or the curated-registration pair (`m20261120_123145_curated_registration_phase1` wipes data, `m20261122_141653_curated_registration_phase2_contract` drops tables and columns; both `down` functions refuse to run).

### 3.1 Code-Only Rollback or v1.5 Flag Toggle (No Incompatible Schema Change)
For v1.5 post-cutover incidents, **first disable the affected mutation toggle (`settings.avatars.enabled: false` and/or `settings.account_verification.manual_enabled: false`) per section 2.4** rather than rolling back binaries past `m20261501`. For patch-level rollbacks **within** the same schema generation (for example v1.5.1 -> v1.5.0):
1. Prefer **Actions → Deploy → Run workflow** with `ref = <previous good SHA>` (reuses the Docker Hub digest without overwriting `:latest`).
2. Or manually on the host: identify the previous working `tqhung0105/fcajdn-page:<prev_sha12>` (or `event-platform:<prev_sha>`) image tag, override `IMAGE_TAG` / `APP_IMAGE`, and recreate `worker`, `scheduler`, `api`, and `proxy`:
   ```bash
   docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod.local up -d --no-deps --force-recreate worker scheduler api proxy
   ./deploy/smoke.sh "<BASE_URL>"
   ```

A code-only rollback is **not** possible once the curated migrations have been applied: the previous (waitlist-era) image expects the dropped tables and columns. After the curated cutover, fix forward, or restore the pre-cutover backup together with the previous image (section 3.2).

#### Code-only rollback to an API before guest-search check-in

1. Stop and drain guest-search writes on every API instance before changing the data. Keep those writes stopped until every API instance runs the older image.
2. As `app_owner`, convert existing guest-search provenance to the ticket-code method supported by the older API.

   ```sql
   UPDATE event_check_ins SET method = 'manual' WHERE method = 'manual_search';
   ```

3. Confirm zero `manual_search` rows, then start the older image. Open the affected event's check-in history and rescan a converted guest's ticket. The history should still show the existing check-in and the scan should return `200 already_checked_in` with the original check-in ID.

### 3.2 Failed Maintenance Migration / Schema Rollback
1. Keep `api` and `worker` stopped (`docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod.local stop api worker`).
2. Restore the pre-migration `.dump` created in step 2.2(4) (verify `.sha256` first!) following [`docs/runbooks/db-restore.md`](./db-restore.md) (`deploy/restore.sh`).
3. Re-deploy the previous application image, run `db-grants` and `doctor --environment production`, start `worker` + `api` + `proxy`, and verify `deploy/smoke.sh` plus `deploy/monitoring/queries.sql`.

---

## 4. Curated Registration Cutover (manual, maintenance window)

This section is the runbook for the curated-registration release (plan: `docs/improvements/curated-registration/implementation-plan.md`; ordered checklist: `docs/improvements/curated-registration/release-checklist.md`). Staging and production execution of this section are **not yet recorded as done**; treat the commands as a procedure to rehearse first.

### 4.1 What the two migrations do

| Migration id | Effect | Irreversible because |
|---|---|---|
| `m20261120_123145_curated_registration_phase1` | **Wipes the event domain**, then adds the curated schema (new `events`, `users`, `event_participations`, `attendee_applications` and `speaker_submissions` columns, relaxed capacity constraints, per-type active unique indexes, restated outbox/e-mail/audit allowlists). | The deleted rows cannot be rebuilt; `down` refuses to run. |
| `m20261122_141653_curated_registration_phase2_contract` | Drops `speaker_submission_fallbacks`, `event_extra_slot_allocations`, `attendee_approval_priority_audits`, `event_capacity_audits`; drops the legacy attendee-application, participation and event columns; restates `ck_event_participations_status` without `waitlisted`; redefines `public.f_hard_delete_event(bigint)`. | Dropped tables/columns cannot be rebuilt; `down` refuses to run. |

(`m20261120_000001_enable_full_event_removal`, from `main`, adds the admin event hard-delete function `f_hard_delete_event` and applies before both; Phase 2 redefines it for the contracted schema.)

**Phase 1 wipe: what it deletes and keeps.**
- Deleted (in this order): `event_check_ins`, `event_tickets`, `speaker_session_feedbacks`, `event_feedbacks`, `attendee_approval_priority_audits`, `event_extra_slot_allocations`, `event_capacity_audits`, `attendee_applications`, `speaker_submission_files`, `speaker_submission_fallbacks`, `speaker_submissions`, `event_participations`, `event_banners`, `email_notifications`, `outbox_events`, `events`.
- Kept: `users`, `user_avatars`, `account_verification_audits`, `email_ownership_policies` (+ audits), `notification_preferences`, `admin_audit_logs` (append-only), `speaker_profiles`, `speaker_applications` (legacy read-only), `seaql_migrations`.
- **Guard:** the wipe aborts unless the environment variable `EVENT_DATA_WIPE_CONFIRM` is exactly `yes` **when it would delete at least one row** (an empty event domain, such as CI or a fresh database, runs without it). The compose `migrate` service forwards `EVENT_DATA_WIPE_CONFIRM` from the release environment (shell or the `--env-file`).
- **Loco queue untouched.** `loco_queue.pg_loco_queue` belongs to `app_queue`; the migration (running as `app_owner`) does not delete from it. Purge the stale `OutboxDispatchWorker` and `SendEmailNotificationWorker` jobs separately (step 6 below).
- **Object storage untouched.** Banner and slide objects referenced by deleted rows stay in the bucket; their keys are logged by the migration (tracing target `event_data_wipe`, level `warn`, one line per key). Export them first (step 4) so they can be removed later by hand or by a bucket lifecycle rule.

**Phase 2 guard (refuses to run with live legacy rows).** Before changing anything, the migration runs these three queries and aborts if any count is above zero (it never deletes such rows silently):

```sql
SELECT count(*) FROM event_participations WHERE status = 'waitlisted';
SELECT count(*) FROM event_extra_slot_allocations WHERE status IN ('allocated', 'consumed');
SELECT count(*) FROM speaker_submission_fallbacks WHERE intent_status = 'requested';
```

After a successful Phase 1 wipe all three are zero. They are non-zero only when Phase 2 would run against a database that did not go through Phase 1 (for example an out-of-order or hand-edited database); in that case stop, restore the verified backup, and apply the migrations in order.

### 4.2 Fail-closed behavior of `deploy/release.sh`

- The two curated migration ids are in the `pending_non_compat` list of `deploy/release.sh`, together with M1–M5 and `m20261401..m20261402`. When `events` already exists and either id is missing from `seaql_migrations`, `release.sh` exits with `release FAILED CLOSED` unless `--maintenance` is given. The check happens before containers are stopped and before `db migrate`.
- Consequently the **automatic** `deploy.yml` run triggered by merging to `main` cannot apply the curated migrations; it fails safely and the previous release keeps running.
- With `--maintenance`, `release.sh` stops `api` and `worker`, verifies zero `app_runtime`/`app_queue` sessions, writes and verifies `deploy/backups/pre-migrate-<UTC>-<sha>.dump` (+ `.toc`, `.sha256`), runs the M5 gate if needed, runs `migrate` as `app_owner`, applies `db-grants` and `doctor`, then starts `worker`, `api`, `proxy` and runs `smoke.sh`. There is **no pause between `migrate` and the worker start**, which is why the queue purge (step 6) happens before `release.sh` is invoked.

### 4.3 Production procedure (manual)

Production deployment is **manual with `maintenance = true`**, after a verified backup. Do not rely on the automatic pipeline.

1. **Announce** the maintenance window to users (text template in section 4.5) at least one working day in advance.
2. **Pre-flight on the host:** confirm the target image (`tqhung0105/fcajdn-page:<sha12>` or `event-platform:<sha>`) for the integration merge commit is available, confirm the server Compose configuration / `deploy/.env.prod` is correct, and decide where release output will be captured (`... 2>&1 | tee deploy/backups/release-<sha>.log`; note this does not capture the `event_data_wipe` key log, see the caveat in step 4).
3. **Maintenance on:** put the proxy in maintenance mode (or announce read-only) and stop `api` and `worker`:
   ```bash
   docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod stop -t 45 api worker
   ```
4. **Backup, verify restore, export storage keys.**
   ```bash
   deploy/backup.sh --env-file deploy/.env.prod --out-dir deploy/backups --retention-days 14
   deploy/restore.sh deploy/backups/<dump>.dump --env-file deploy/.env.prod     # restore drill into event_platform_restore
   ```
   Record the dump path and its sha256 in the release notes. Record the row counts that must survive the wipe:
   ```sql
   SELECT (SELECT count(*) FROM users) AS users, (SELECT count(*) FROM admin_audit_logs) AS admin_audit_logs;
   ```
   Export the storage keys the wipe will orphan (authoritative list, from the live database, as `app_owner`):
   ```sql
   SELECT 'event_banner' AS kind, object_key FROM event_banners
   UNION ALL
   SELECT 'speaker_submission_file', object_key FROM speaker_submission_files
   ORDER BY 1, 2;
   ```
   Save the output as `orphaned-objects.csv` next to the backup; this SQL export is the authoritative record. Do not delete the objects yet.

   **Log capture caveat (rehearsal finding).** The migration also logs each orphaned key under the tracing target `event_data_wipe`, but with the default Loco logger configuration **those lines are not emitted at all** (a rehearsal captured 0 matches). They appear only when the migrate process runs with `RUST_LOG="warn,event_data_wipe=warn,sea_orm_migration=info"`. The operator MUST set that `RUST_LOG` when running the Phase 1 migrate and capture the output, for example `RUST_LOG="warn,event_data_wipe=warn,sea_orm_migration=info" cargo loco db migrate 2>&1 | tee migrate.log; grep event_data_wipe migrate.log > orphaned-objects.log`. In production the compose `migrate` service does **not** forward `RUST_LOG` today, so either run Phase 1 once by hand first (`docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod run --rm --no-deps -e RUST_LOG="warn,event_data_wipe=warn,sea_orm_migration=info" -e EVENT_DATA_WIPE_CONFIRM=yes migrate 2>&1 | tee deploy/backups/migrate.log`, then `grep event_data_wipe deploy/backups/migrate.log > orphaned-objects.log`; the later `release.sh` migrate finds nothing left to do) or rely on the SQL export above. **An empty `orphaned-objects.log` after a wipe of a database that had banners or slide files means the capture failed**, not that nothing was orphaned; fall back to `orphaned-objects.csv`.
5. **Set the wipe confirmation for this single release.** Add `EVENT_DATA_WIPE_CONFIRM=yes` to `deploy/.env.prod` on the host (or export it in the shell that runs `release.sh`). Remove it again after step 8.
6. **Purge the Loco queue** (api/worker still stopped) as `app_queue`; the statement tolerates a missing queue table on a cold database:
   ```bash
   docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod exec -T postgres \
     psql -U app_queue -d event_platform -v ON_ERROR_STOP=1 -c "DO \$\$ BEGIN IF to_regclass('loco_queue.pg_loco_queue') IS NOT NULL THEN DELETE FROM loco_queue.pg_loco_queue WHERE name IN ('OutboxDispatchWorker', 'SendEmailNotificationWorker'); END IF; END \$\$;"
   ```
   Auth e-mail jobs (`AuthEmailWorker`) are left alone.
7. **Migrate Phase 1 then Phase 2 (one `db migrate`, in id order) through the release script:**
   ```bash
   ./deploy/release.sh --maintenance --env-file deploy/.env.prod --no-build --image-tag <sha> --s3 2>&1 | tee deploy/backups/release-<sha>.log
   ```
   (or `deploy/remote-deploy.sh --maintenance`, or the manual **Actions -> Deploy -> Run workflow** with `maintenance = true` and `ref = <sha>`; for the workflow path `EVENT_DATA_WIPE_CONFIRM=yes` must already be in the host env file.) The script refuses to continue if any step fails; do not re-run it blindly, read the failing step first.
8. **Remove `EVENT_DATA_WIPE_CONFIRM`** from `deploy/.env.prod`.
9. **Post-migration verification** (section 4.4) before announcing the site open. Stop conditions in 4.4 mean: keep traffic off and recover by restore (section 3.2 / `db-restore.md` section 8).
10. **Smoke test** (checklist in `release-checklist.md`), then re-enable traffic and send the "maintenance finished" notice.
11. **Later, bucket cleanup:** after the release is accepted, remove the keys in `orphaned-objects.csv` from the bucket (or leave them to a lifecycle rule). Never remove them before acceptance: a restore of the pre-cutover backup references them again.

**Rehearsal note:** `deploy/postgres/harden.sql` (applied by `db-grants` after migrate) needs the application roles (`app_owner`, `app_runtime`, `app_queue`) to exist, so it can only be rehearsed on a database created with `deploy/postgres/roles.sql`; a bare local database without those roles cannot run it.

### 4.4 Post-migration verification SQL

Run as `app_owner` (for example `docker compose ... exec -T postgres psql -U app_owner -d event_platform`). Every query below must return the stated value; any other result is a **stop condition**.

```sql
-- a) Both curated migrations are recorded: expect 2 rows.
SELECT version FROM seaql_migrations WHERE version LIKE '%curated_registration%' ORDER BY version;

-- b) Wipe result, right after Phase 1 and before any user traffic: every count = 0.
SELECT (SELECT count(*) FROM events) AS events, (SELECT count(*) FROM event_participations) AS participations,
       (SELECT count(*) FROM attendee_applications) AS applications, (SELECT count(*) FROM speaker_submissions) AS submissions,
       (SELECT count(*) FROM outbox_events) AS outbox, (SELECT count(*) FROM email_notifications) AS emails;
-- users and admin_audit_logs must equal the counts recorded in step 4 (admin_audit_logs may be higher only by rows written after the cutover).

-- c) Schema shape: venue_capacity_limit is NOT NULL (expect 'NO'), both per-type indexes exist (expect 2),
--    the old single index is gone (expect 0).
SELECT is_nullable FROM information_schema.columns WHERE table_schema = 'public' AND table_name = 'events' AND column_name = 'venue_capacity_limit';
SELECT count(*) FROM pg_indexes WHERE indexname IN ('uq_ep_active_attendee_per_event_user', 'uq_ep_active_speaker_per_event_user');
SELECT count(*) FROM pg_indexes WHERE indexname = 'uq_event_participations_active';

-- d) Stop condition: an approved speaker that still holds a live attendee row. Expect 0.
SELECT count(*) FROM event_participations s
  JOIN event_participations a ON a.event_id = s.event_id AND a.user_id = s.user_id
       AND a.participation_type = 'attendee' AND a.status IN ('registered', 'pending')
 WHERE s.participation_type = 'speaker' AND s.status = 'approved';

-- e) Admin event removal function was redefined for the contracted schema. Expect 0.
SELECT count(*) FROM pg_proc WHERE proname = 'f_hard_delete_event'
   AND prosrc ~ '(extra_slot|speaker_submission_fallbacks|capacity_audits|priority_audits)';
```

Then run the monitoring queries of `deploy/monitoring/queries.sql`:

- **Query 6** (`registration_counter_drift`, `published_without_outbox`, `approved_speaker_count_drift`): all `0` (counter-mismatch stop condition).
- **Query 9** (attendee application invariants): all four counts `0`.
- **Query 16** (Phase 2 contraction): `legacy_tables_present = 0` and `legacy_columns_present = 0`. Non-zero means Phase 2 did not run (or a pre-Phase-2 backup was restored).
- **Query 18** (curated ticket gating): `premature_tickets_on_unconfirmed_rows = 0`. A ticket must exist only for a `registered` attendee row, never for a `pending` one.
- Also `api task check_registration_counters` and `api task ops_report` (`healthy: true`).

Application-level stop conditions (verify in the smoke test, not in SQL): an inadmissible ticket accepted at check-in; public event JSON leaking `registered_count`, `seats_remaining` or `venue_capacity_limit`; a silently rejected applicant seeing `rejected` or the `review_note` before finalize; deadlocks or lock timeouts in the API/worker logs.

### 4.5 User announcement template (English)

```
Subject: Scheduled maintenance: event registration is changing

Hello,

On <date> from <start time> to <end time> (<timezone>) the platform will be unavailable while we
upgrade event registration.

What changes:
- Applications are now reviewed by the organizers. Applying does not guarantee a seat, and
  you will be told the result after the organizers finalize the attendee list.
- Please complete your profile (occupation, cloud experience, job title, LinkedIn and Facebook
  links) before applying. Organizers use it to review applications.
- You can apply as an attendee and submit a speaker proposal for the same event; the two are
  handled separately.
- The waiting list is retired.

Data note: events, registrations and speaker proposals created before the upgrade are cleared as
part of this release. Your account and login are kept. If you had a registration for an upcoming
event, please apply again after the upgrade.

If you have questions, reply to this e-mail.

The organizers
```

Replace the bracketed values before sending. Recipient-facing system e-mails remain Vietnamese; this announcement is operator-written.

### 4.6 Rollback

Rollback is **restore from backup**, never a down migration.
1. Keep `api` and `worker` stopped.
2. Restore the verified `pre-migrate-<UTC>-<sha>.dump` (check `.sha256`) per `db-restore.md` sections 3 and 8.
3. Redeploy the **previous** application image (`tqhung0105/fcajdn-page:<previous sha12>` or `event-platform:<previous sha>`) via **Actions → Deploy → Run workflow** with `ref = <previous sha>`; the curated image cannot run against the restored legacy schema.
4. Run `db-grants` and `doctor --environment production`, start `worker`, `api`, `proxy`, run `smoke.sh` and `deploy/monitoring/queries.sql`.
5. Do not delete the orphaned storage keys; the restored rows reference them.
6. Fix forward on a branch, rehearse again on staging, and repeat the procedure.
