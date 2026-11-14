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
4. Re-applies `deploy/postgres/harden.sql` (`REVOKE DELETE` and `seaql_migrations` protection).
5. Runs `outbox_sweep` and `email_notification_sweep` against the restored database (design 12.5), before any report.
6. Computes the section 19.3 counts: the three data-integrity invariants are a **hard gate** (any non-zero count fails the drill), the expired-lease count is reported only.
7. Runs `check_registration_counters`, then `ops_report allow_degraded:true` (prints the JSON, never fails the drill).

Database passwords and URLs are handed to the containers through the environment (`-e NAME`, no value), so they never appear on a host command line.

### What `RESTORE DRILL PASSED` means

It means: the archive is readable, restores cleanly under the right owners, ACLs and `search_path`, and the restored data satisfies the three integrity invariants (no registration counter drift, no published/cancelled/completed event in the last 30 days without its `event.published` outbox row, no speaker without a profile). A consistent `pg_dump` snapshot must satisfy these, so a violation means a bad backup or data corruption and exits 1 with `restore FAILED`.

It does **not** mean the restored data is operationally quiet. These are expected on restored data and are never a drill failure; read them in the printed `ops_report` JSON and the `NOTE` lines:
- Expired leases (`expired_leases` in the invariant line, `expired_*_leases_gt_0`): rows that were `processing` or `sending` when the dump was taken. No worker runs against the drill database (it would send real email), so they stay expired; a worker reclaims them after a real cutover (design 12.5).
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
