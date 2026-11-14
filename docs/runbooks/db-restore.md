# Runbook: Database Backup & Restore

Target recovery objectives (design 3.9, 14.7): RPO <= 5 minutes via managed PITR in production; quarterly restore drills tested with logical `pg_dump -Fc`.

## 1. Automated & Manual Logical Backups

`deploy/backup.sh` takes a custom-format compressed dump (`pg_dump -Fc --no-owner --no-acl`) as `app_owner`, verifies the archive TOC with `pg_restore -l`, and prunes local dumps older than `BACKUP_RETENTION_DAYS` (default 14):

```sh
deploy/backup.sh --env-file deploy/.env.prod --out-dir deploy/backups --retention-days 14
```

- `app_owner` owns `public` and has `USAGE` + `SELECT` on `loco_queue` (applied by `deploy/postgres/roles.sql`), so every dump includes both application tables and `loco_queue.pg_loco_queue`.
- Schedule `deploy/backup.sh` daily via cron or a systemd timer, and ship dumps off-host (for example encrypted object storage in another region/account). Never store `.dump` files in Git.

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
5. Asserts all four section 19.3 SQL invariants return `0`.
6. Executes `check_registration_counters`, `outbox_sweep`, `email_notification_sweep`, and `ops_report` against the restored database.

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
