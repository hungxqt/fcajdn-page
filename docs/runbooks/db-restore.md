# Runbook: Database Backup & Restore

Target recovery objectives (design 3.9, 14.7): RPO <= 5 minutes via managed PITR in production; quarterly restore drills tested with logical `pg_dump -Fc`.

## 1. Automated & Manual Logical Backups

`deploy/backup.sh` takes a custom-format compressed dump (`pg_dump -Fc --no-owner --no-acl`) as `app_owner`, verifies the archive TOC with `pg_restore -l`, and prunes local dumps older than `BACKUP_RETENTION_DAYS` (default 14):

```sh
deploy/backup.sh --env-file deploy/.env.prod --out-dir deploy/backups --retention-days 14
```

- `app_owner` owns `public` and has `USAGE` + `SELECT` on `loco_queue` (applied by `deploy/postgres/roles.sql`), so every dump includes both application tables and `loco_queue.pg_loco_queue`.
- Dumps hold all user PII and password hashes. `backup.sh` sets `umask 077` (directory `0700`, files `0600`); keep it that way.
- Schedule `deploy/backup.sh` daily via cron or a systemd timer, and ship dumps off-host, encrypted (for example object storage in another region/account). Never store `.dump` files in Git.
- `backup.sh` and `restore.sh` drive the Compose `postgres` container and refuse to run when `DB_HOST` is anything else. With managed Postgres (RDS / Cloud SQL), rely on the provider's snapshots and PITR (section 3); a weekly logical dump there is a `pg_dump -Fc` you run against `DB_HOST` yourself (design 14.7).

## 2. Quarterly Restore Drill (Non-Destructive)

`deploy/restore.sh` restores into a separate database (`event_platform_restore` by default, refusing to touch the primary DB unless `--allow-overwrite-primary` is set) and automates every verification step:

```sh
deploy/restore.sh deploy/backups/<dump-file>.dump --env-file deploy/.env.prod
```

What `restore.sh` does:
1. Validates the archive TOC (`pg_restore -l`).
2. Recreates `event_platform_restore` owned by `app_owner` and restores:
   - schema `public` as `app_owner` (triggering `DEFAULT PRIVILEGES` for `app_runtime`);
   - schema `loco_queue` as `app_queue` (granting read access back to `app_owner`).
3. Re-applies database-scoped `search_path` (which `pg_dump` does not back up!):
   - `ALTER ROLE app_queue IN DATABASE <db> SET search_path = loco_queue;`
   - `ALTER ROLE app_owner IN DATABASE <db> SET search_path = public, loco_queue;`
4. Re-applies `deploy/postgres/harden.sql` (`REVOKE DELETE` on `users`, `speaker_applications`, `event_participations`, `attendee_applications`, `speaker_submissions`, `speaker_submission_files`, `user_avatars`, `email_ownership_policies`, `event_feedbacks`, `speaker_session_feedbacks`, and `event_banners`; append-only `REVOKE UPDATE, DELETE` on `account_verification_audits`, `email_ownership_policy_audits`, and `admin_audit_logs`; `GRANT EXECUTE ON FUNCTION public.f_vn_fold(text) TO app_runtime`; M3 freeze `REVOKE INSERT, UPDATE, DELETE` on legacy `speaker_applications` and `speaker_profiles`; the lock-down of the `SECURITY DEFINER` function `public.f_hard_delete_event(bigint)` used by admin event removal; and read-only `seaql_migrations` protection). The tables dropped by the curated Phase 2 migration (`speaker_submission_fallbacks`, `event_extra_slot_allocations`, `attendee_approval_priority_audits`, `event_capacity_audits`) no longer exist and are not part of `harden.sql`.
5. Runs `outbox_sweep` and `email_notification_sweep` against the restored database (design 12.5), before any report. (`submission_file_cleanup` and `avatar_cleanup` are intentionally **not** run during a restore drill because they touch object storage.)
6. Computes the section 19.3, 19.3.6, and 19.6 counts: the data-integrity invariants are a **hard gate** (any non-zero count fails the drill: registration/speaker counter drift, missing `event.published` outbox row, post-`m20261401` `attendee` rows missing `attendee_applications`, `pending` rows missing applications, review decision/status mismatches, duplicate active/pending avatars, active avatars missing `activated_at` or marked deleted, retired avatars missing `purge_after`/`retired_at`/`retired_reason`, avatar key mismatches, method/ownership vs `email_verified_at` mismatches, missing/mismatched `account_verification_audits`, and completed-verification leftover tokens), while expired leases and aged `stale_pending_avatars` / `retired_unpurged_avatars_1h` counts are reported as informational `NOTE`s only.
7. Runs `check_registration_counters`, then `ops_report allow_degraded:true` (prints the JSON, never fails the drill).

Database passwords and URLs are handed to the containers through the environment (`-e NAME`, no value), so they never appear on a host command line.

### What `RESTORE DRILL PASSED` means

It means: the archive is readable, restores cleanly under the right owners, ACLs and `search_path`, and the restored data satisfies sections 19.3, 19.3.6, and 19.6 integrity invariants (zero registration/speaker counter drift on `event_participations`, no published/cancelled/completed event in the last 30 days without its `event.published` outbox row, zero post-cutover orphan `attendee` rows without `attendee_applications`, zero application decision/status mismatches, valid `user_avatars` lifecycle/key states, valid `account_verification_method` / `email_ownership_verified_at` / leftover-token invariants, and `account_verification_audits` parity; historical pre-v1.4 `attendee` rows and pre-v1.5 legacy verified accounts with `account_verification_method IS NULL` remain valid without fabricated rows). A consistent `pg_dump` snapshot must satisfy these, so a violation means a bad backup or data corruption and exits 1 with `restore FAILED`.

It does **not** mean the restored data is operationally quiet. These are expected on restored data and are never a drill failure; read them in the printed `ops_report` JSON and the `NOTE` lines:
- Expired leases (`expired_leases` in the invariant line, `expired_*_leases_gt_0`): rows that were `processing` or `sending` when the dump was taken. No worker runs against the drill database (it would send real email), so they stay expired; a worker reclaims them after a real cutover (design 12.5).
- Aged avatar cleanup timers (`stale_pending`, `retired_unpurged_1h` `NOTE` lines): pending/retired avatar timers look overdue against `now()` on historical dumps, and cleanup is deliberately skipped during the drill so restored metadata never deletes live storage objects.
- `outbox_oldest_unfinished_gt_600s`, `queue_backlog_5m_gt_0`, `email_pending_stale_1h_gt_0`: the data is as old as the dump, so queued and pending work looks stale.
- `email_failed_1h_gt_5pct`, `outbox_failed_gt_0`, `queue_failed_1h_gt_3`: failures that were already in the dump (note the 1 h windows are relative to now, so old failures age out of them).

To cut over for real, follow section 3 step 4 (sweeps, `ops_report` must be `healthy: true`, smoke test) on the live database.

### After the drill

The restored database is a full copy of production PII that `app_runtime` and `app_queue` can connect to, and it doubles storage. Drop it when done:
```sh
docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod exec -T postgres \
  psql -U db_admin -d postgres -c 'DROP DATABASE event_platform_restore;'
```
(Use the `POSTGRES_SUPERUSER` from the env file if it is not `db_admin`; inside the container the socket is trusted.)

## 3. Managed Postgres PITR Recovery (Operator Procedure)

When recovering a corrupted production database using managed Postgres (RDS / Cloud SQL):
1. Trigger a point-in-time restore to a **new** instance timestamped just before the incident.
2. Re-apply database-scoped `search_path` on the restored instance if the provider's snapshot omitted or renamed the DB:
   ```sql
   ALTER ROLE app_queue IN DATABASE event_platform SET search_path = loco_queue;
   ALTER ROLE app_owner IN DATABASE event_platform SET search_path = public, loco_queue;
   ```
3. Verify `app_runtime` still lacks DDL/DELETE on protected tables by re-running `deploy/postgres/harden.sql`.
4. Point `DB_HOST` in `deploy/.env.prod` at the new instance, restart `worker` and `api`, and run:
   - `docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod --profile tools run --rm --no-deps doctor`
   - `docker compose ... --profile tools run --rm --no-deps api task check_registration_counters`
   - `docker compose ... --profile tools run --rm --no-deps api task outbox_sweep`
   - `docker compose ... --profile tools run --rm --no-deps api task email_notification_sweep`
   - `docker compose ... --profile tools run --rm --no-deps api task ops_report`
   - `deploy/smoke.sh https://<your-domain>`
5. If reclaiming an in-place logical restore into `event_platform`: stop `api` and `worker` first, take a safety dump of the broken DB, run `deploy/restore.sh <dump> --target-db event_platform --allow-overwrite-primary`, then start `worker`, `api`, and `proxy`.

## 4. One-Time Grant Upgrade for Databases Created Before review-a m11

`roles.sql` runs once, at initdb, so a database initialised before `app_owner` was given read access to `loco_queue` would make `backup.sh` fail with `permission denied for schema loco_queue`. As the superuser, run once in the application database (psql connected to it):
```sql
GRANT USAGE ON SCHEMA loco_queue TO app_owner;
GRANT SELECT ON ALL TABLES IN SCHEMA loco_queue TO app_owner;
GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA loco_queue TO app_owner;
ALTER DEFAULT PRIVILEGES FOR ROLE app_queue IN SCHEMA loco_queue GRANT SELECT ON TABLES TO app_owner;
ALTER DEFAULT PRIVILEGES FOR ROLE app_queue IN SCHEMA loco_queue GRANT USAGE, SELECT ON SEQUENCES TO app_owner;
```

## 5. Object Storage (`speaker_submission_files`) Backup, Restore Synchronization & Consistency Validation

In v1.3, presentation slide metadata lives in Postgres (`speaker_submission_files`), while PDF/PPTX object bytes live in private S3-compatible object storage under keys `submission-files/<file_pid>` (design 4.5, 6.7, 14.7). Postgres dumps/PITR and object storage backups are independent and **not** transactionally atomic across a restore boundary.

### Bucket Backup & Retention (Design 14.7)
- Enable **bucket versioning** (or daily cross-bucket / cross-region replication) on `STORAGE_BUCKET` with non-current version and replica retention `>=` your database backup/PITR retention window (>= 14 days).
- Keep the bucket strictly private (no public read/write ACLs). Do not allow lifecycle rules to permanently expire non-current versions before your DB retention window closes.

### Post-Restore / PITR Synchronization Procedure
When recovering Postgres to a backup or PITR timestamp `T`:

1. **Keep `api` and `worker` stopped (or `submission_file_cleanup` paused) until reconciliation finishes**, so cleanup does not permanently purge objects created or retained across `T`.
2. **Reconcile `active` DB rows whose object is missing in storage**:
   - Because `submission_file_cleanup` purges objects for ended files (`superseded`, `rejected`, `expired`, `deleted`) and retention-expired records (`ended_file_retention_days = 30`), rolling Postgres back to an earlier timestamp `T` can restore `speaker_submission_files` rows (`status = 'active'`) whose object key was deleted *after* `T`.
   - List active file keys from the restored database:
     ```sql
     SELECT f.pid, f.object_key, f.completed_at, s.pid AS submission_pid, e.pid AS event_pid
     FROM speaker_submission_files f
     JOIN speaker_submissions s ON s.id = f.submission_id
     JOIN event_participations p ON p.id = s.participation_id
     JOIN events e ON e.id = p.event_id
     WHERE f.status = 'active'
     ORDER BY f.id;
     ```
   - Check each `object_key` against `STORAGE_BUCKET` (`aws s3api head-object` / `mc stat`). For any missing object:
     - First restore the version valid at `T` from bucket versioning or the replica bucket.
     - Confirm `settings.submission_files.missing_object_reported_as_not_found` (`true` in `config/production.yaml`) aligns with your bucket IAM policy (`s3:ListBucket` granted so missing keys report `NotFound` rather than `PermissionDenied` `503`).
     - If an object was permanently lost before versioning/replication caught it, notify the affected event organizer/speaker so the author can re-upload while `speaker_materials_closes_at` (or `starts_at`) remains open.
3. **Identify & quarantine orphan objects under `submission-files/`**:
   - Uploads completed after `T` (or abandoned `pending` uploads written after the restored snapshot) leave objects in `STORAGE_BUCKET` with no `pending` or `active` row in `speaker_submission_files`.
   - Export all live DB keys (`SELECT object_key FROM speaker_submission_files WHERE object_deleted_at IS NULL;`), list keys under prefix `submission-files/`, and **explicitly ignore `submission-files/_probe/`** (reserved for `probe_storage` sentinel checks, `submission-files/_probe/sentinel` and transient `absent-*` probes).
   - Dry-run the diff first; move or delete confirmed orphan objects (not present in `speaker_submission_files WHERE object_deleted_at IS NULL`) only after verifying no recent legitimate upload is still in flight.
4. **Run `submission_file_cleanup` (including `mode:audit`) & Verify `queries.sql` Query 8**:
   - Start Postgres/storage and run `submission_file_cleanup` to execute `probe_storage`, expire abandoned `pending` uploads, apply retention rules, backfill legacy `etag`s (`V26`), and purge queued deletes, followed by `mode:audit` to verify that every `active` file's live S3/MinIO `size_bytes` and `etag` match PostgreSQL:
     ```sh
     docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod \
       --profile tools run --rm --no-deps api task submission_file_cleanup
     docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod \
       --profile tools run --rm --no-deps api task submission_file_cleanup mode:audit
     ```
     Confirm the structured JSON log shows `"probe":"Ok"`, `integrity_mismatches = 0`, and zero `storage_probe_failed` events.
   - Run `deploy/monitoring/queries.sql` (as `app_owner`) and verify **Query 6** (`registration_counter_drift`, `published_without_outbox`, `approved_speaker_count_drift`), **Query 8** (`stale_pending_uploads`, `unpurged_ended_files_1h`, `unpurged_ended_files_24h`, `file_ownership_or_key_violation`, `overdue_retention_active_files`, `post_v26_active_without_etag`), and **Queries 9–11** (section 19.3.6 attendee-application invariants) all return `0` before resuming traffic.

## 6. v1.5 Object Storage (`user_avatars`) Restore Quarantine & Audit Synchronization

In v1.5, avatar lifecycle metadata lives in `user_avatars` (with optimistic version `users.avatar_version` and append-only `account_verification_audits`), while transcoded WebP object bytes live in `STORAGE_BUCKET` under `avatars/<owner_pid>/<avatar_pid>.webp` (`settings.avatars.object_prefix = "avatars/"`, design 4.6, 6.15, 14.9). Because Postgres dumps/PITR and bucket versioning/replication are not atomic across a restore boundary:

1. **Keep `api` and `worker` stopped until reconciliation finishes** (so neither `avatar_cleanup` nor `avatar_inventory_sweep` runs against an un-reconciled bucket or deletes objects written after `T`).
2. **Never purge or rewrite `account_verification_audits` or `email_ownership_policy_audits`**: both tables are append-only (`REVOKE UPDATE, DELETE` in `harden.sql`, no `purge_history` cleanup per design 14.9 / 14.10). Do not manually fabricate audits for pre-v1.5 legacy verified users (`account_verification_method IS NULL`).
3. **Reconcile `active` avatars against object storage**:
   - Restoring Postgres to timestamp `T` can revive an `active` `user_avatars` row whose underlying object was later replaced and purged after `T`:
     ```sql
     SELECT a.pid AS avatar_pid, u.pid AS owner_pid, a.object_key, a.activated_at
     FROM user_avatars a
     JOIN users u ON u.id = a.user_id
     WHERE a.status = 'active'
     ORDER BY a.id;
     ```
   - Verify each `object_key` exists via storage `HEAD`/`stat` (`aws s3api head-object` / `mc stat`), distinguishing `NotFound` from `403 PermissionDenied` / `5xx` (never treat IAM/transient failures as object loss, design 19.6).
   - For any genuine `NotFound`, restore the object version valid at `T` from bucket versioning or cross-region replication. If permanently lost, keep DB/storage consistent cleanly rather than letting `avatar_cleanup` alter unrelated rows.
4. **Restore Quarantine & `avatar_cleanup` / `avatar_inventory_sweep` Safety**:
   - Scheduled `avatar_cleanup` (every 10 minutes) expires timed-out `pending` uploads (`pending_ttl_seconds = 300`) and purges `retired` rows past `purge_after` (`purge_grace_seconds = 3600` = 1h), retrying transient/permission failures with exponential backoff (`1..60` minutes) and alerting after 1h (`avatar cleanup purge overdue (>= 1h)`, `NFR-AV-03`).
   - Scheduled `avatar_inventory_sweep` (`avatar_cleanup mode:inventory`, daily at `03:30 UTC` in `config/production.yaml`) scans **only** `avatars/` (never touches `submission-files/`), re-deletes objects belonging to `retired` rows past `purge_after` (even if `object_deleted_at` is already populated, catching late PUTs), and **quarantines unindexed objects** lacking a `user_avatars` row (for example uploads created after restore point `T`) with warning log `"unindexed object under avatars/ quarantined for restore reconciliation"` (`age_hours`, `eligible_after_quarantine` with `>= 24h` quarantine floor, `design 4.6, 14.9`).
   - **Never auto-delete newly quarantined objects immediately after restore.** Keep unindexed `avatars/` objects quarantined for at least **24 hours**, reconcile their `LastModified` timestamps against restore timestamp `T` and pre-incident backups, and only remove confirmed post-`T` orphan objects (or re-verify the chosen restore timestamp `T`) manually.
   - The same quarantine rule covers `contribution-evidence/` (ADR-057). The daily `contribution_evidence_inventory_sweep` (`contribution_evidence_cleanup mode:inventory`, `03:50 UTC`) scans **only** `contribution-evidence/`, deletes the objects of `expired` `contribution_evidence` rows, keeps the objects of `pending` and `attached` rows, and **only logs** objects without a row (warning `"unindexed object under contribution-evidence/ quarantined for restore reconciliation"` with `age_hours` and `eligible_after_quarantine`). It never deletes them: reconcile them against restore timestamp `T` and remove confirmed post-`T` objects manually, as for `avatars/`.
5. **Run verification queries and cleanup**:
   - Run `deploy/monitoring/queries.sql` as `app_owner` and confirm **Query 12** (`user_avatars` / `NFR-AV-03`), **Query 13** (`19.6` verification & audit parity), and **Query 15** (`19.7` policy singleton & audit invariants) return `0` across all integrity columns, and review **Query 14** (`require_email_ownership_for_password_reset` and `require_email_ownership_for_event_emails` effective policy flags).
   - Start `worker` and `api`, run `api task avatar_cleanup` (`--profile tools`) and optionally `api task avatar_cleanup mode:inventory`, and confirm `pending_oldest_age_secs` / `retired_unpurged_count` settle and no `storage_permission_denied` errors occur.

## 7. v1.11 (Wave 2) Object Storage (`event_banners`) & Append-Only Audit Tables Restore Synchronization

In `v1.11` (Wave 2), event cover banner lifecycle metadata lives in `event_banners` (with optimistic `events.banner_version` and `ON DELETE SET NULL` + immutable `event_pid`), transcoded `<= 1280x720` sRGB lossless WebP bytes live in `STORAGE_BUCKET` under `event-banners/<event_pid>/<banner_pid>.webp`, and `admin_audit_logs` (`V53`) is strictly append-only (`REVOKE UPDATE, DELETE` in `deploy/postgres/harden.sql`):

1. **Keep `api` and `worker` stopped (so `event_banner_cleanup` does not run) until storage reconciliation finishes.**
2. **Never purge or rewrite `admin_audit_logs`**: the audit table is append-only (`REVOKE UPDATE, DELETE FROM app_runtime`) and exempt from `purge_history`.
3. **Reconcile `active` event banners against `STORAGE_BUCKET`**:
   - Rolling Postgres back to timestamp `T` can restore an `active` `event_banners` row whose object under `event-banners/<event_pid>/<banner_pid>.webp` was later replaced/removed and purged after `T`:
     ```sql
     SELECT b.pid AS banner_pid, b.event_pid, b.object_key, b.activated_at
     FROM event_banners b
     WHERE b.status = 'active'
     ORDER BY b.id;
     ```
   - Verify each `object_key` via `aws s3api head-object` / `mc stat` (distinguishing `404 NotFound` from `403`/`5xx`). Restore any genuinely missing object from bucket versioning or cross-region replication valid at `T`.
   - Quarantine unindexed objects under `event-banners/` created after `T` for at least 24 hours before manual cleanup (never touch `submission-files/` or `avatars/` while reconciling `event-banners/`).
4. **Run post-restore reconciliation queries & `event_banner_cleanup`**:
   - Run `deploy/monitoring/queries.sql` (including Wave 2 `v1.11` reconciliation checks, design `19.3.11`, and the curated Queries 16 and 18), run `api task event_banner_cleanup` (`--profile tools`), and verify `api task ops_report` (`healthy: true`) or `/admin/health` (`API-101`).
   - Also verify any active `sponsor_logos` objects under `sponsor-logos/<sponsor_pid>/<logo_pid>.webp` exist before running `api task sponsor_logo_cleanup`, and quarantine post-`T` unindexed `sponsor-logos/` objects for at least 24 hours without touching `submission-files/`, `avatars/`, `event-banners/`, `event-photos/`, or `contribution-evidence/`.

## 8. Curated Registration Migration and Restore Pairing

Rollback of the curated-registration release is **restore from backup**. Both curated migrations are forward-only: `down` refuses to run in `m20261120_123145_curated_registration_phase1` and in `m20261122_141653_curated_registration_phase2_contract`, and the dropped tables, columns and wiped rows cannot be rebuilt.

1. **Pairing rule.** A backup taken before the cutover (the `pre-migrate-<UTC>-<sha>.dump` that `deploy/release.sh --maintenance` writes, or a manual `deploy/backup.sh` dump) holds the legacy schema and the old event data. Restore it only together with the application image that was running at that time (`event-platform:<previous sha>`), never with the curated image: the curated binary expects the Phase 1 and Phase 2 schema and would fail `doctor`. A backup taken after the cutover holds the curated schema and must be restored with the curated image.
2. **Never replay or undo migrations by hand.** Do not re-run the event-domain wipe, do not run `db down`, and do not try to recreate the dropped legacy tables. After restoring a pre-cutover dump, `seaql_migrations` lists neither curated migration, so a later release re-applies them (Phase 1 again needs `EVENT_DATA_WIPE_CONFIRM=yes`).
3. **Restore into the live database** (maintenance window, `api` and `worker` stopped): follow section 3 step 5 (`deploy/restore.sh <dump> --target-db event_platform --allow-overwrite-primary`), then `db-grants`, `doctor --environment production`, start `worker`, `api`, `proxy`, run `deploy/smoke.sh`.
4. **Loco queue.** The curated cutover purges leftover `OutboxDispatchWorker` and `SendEmailNotificationWorker` jobs (see `release.md` section 4). A restore brings back the queue rows that existed at dump time, which may point to outbox or notification rows that no longer match; after any restore run `api task outbox_sweep` and `api task email_notification_sweep`, and purge stale queue jobs as `app_queue` if `ops_report` reports a backlog (`stuck-outbox.md` Case C).
5. **Object storage.** The Phase 1 wipe does not delete banner or slide objects; they are listed in the migration log (`event_data_wipe` target, `orphaned-objects.log`). After restoring a pre-cutover dump those objects are referenced again, so do not delete the orphaned keys until the release is accepted. After restoring a post-cutover dump, the orphan list is still valid and the objects can be removed (or left to a bucket lifecycle rule).
6. **Verify after a post-cutover restore** with `deploy/monitoring/queries.sql`: Query 6 (counter drift = 0), Query 9 (attendee application invariants = 0), Query 16 (Phase 2 contraction, both counts `0`), Query 18 (`premature_tickets_on_unconfirmed_rows = 0`), and `api task check_registration_counters`. Query 16 returns non-zero on a database restored from a pre-Phase-2 backup until the forward migration has run; that is expected.
7. `users` and `admin_audit_logs` survive the Phase 1 wipe, so a recovery after the cutover must keep them; never purge `admin_audit_logs`.

## 9. Google OAuth, Step-Up Proofs & Secret Rotation Runbook

### 9.1 Backup & Restore Characteristics (`m20262101_000001_google_oidc_and_identity`)
- `user_oauth_identities` is durable identity state (`ON DELETE RESTRICT` to `users`), preserved in all logical `pg_dump` backups and PITR snapshots.
- `oauth_transactions` (`pkce_verifier_ciphertext`, `pkce_verifier_nonce`) and `user_step_up_proofs` are short-lived ephemeral security artifacts (`600s` / `300s` TTL) pruned periodically by `session_cleanup` and `purge_history`.
- **Important:** Do NOT run application traffic until `GOOGLE_OAUTH_STATE_ENCRYPTION_KEY` matches the active environment. Because `oauth_transactions` expire within 10 minutes, a key mismatch only aborts in-flight redirects from before restart cleanly (`invalid_state`).
- Verify restored DB integrity after migration with `deploy/monitoring/queries.sql` Queries 19–21 (`users` credential & nullable password checks, `user_oauth_identities`, expired transaction backlog).

### 9.2 Secret Rotation Procedures
- **`GOOGLE_OAUTH_STATE_ENCRYPTION_KEY`:** Rotating during low traffic (or brief drain) immediately invalidates in-flight `<10m` OAuth login/link redirects cleanly with `?oauth_error=invalid_state` without affecting existing sessions or `user_oauth_identities`. Generate 32 random bytes (`openssl rand -base64 32`), update `deploy/.env.prod`, and recreate `api`.
- **`GOOGLE_OAUTH_CLIENT_SECRET`:** Create a secondary client secret in Google Cloud Console first, update `GOOGLE_OAUTH_CLIENT_SECRET` in `deploy/.env.prod`, roll `api`, confirm `Continue with Google` succeeds, then revoke the old secret in Google Cloud Console.
