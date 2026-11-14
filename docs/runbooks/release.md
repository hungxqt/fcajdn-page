# Runbook: Release & Rollback

Matches design section 14.6. Zero-downtime schema changes require backward-compatible **expand -> migrate -> contract** migrations because existing `api` containers remain online while `migrate` applies schema changes.

## 1. Pre-Release Checks

1. Ensure the working tree matches the target commit SHA (`git status` clean) and CI/local tests passed.
2. Take a pre-release database backup (if running a schema migration):
   ```sh
   deploy/backup.sh --env-file deploy/.env.prod
   ```
3. Confirm `deploy/.env.prod` has `ALLOW_INSECURE_LOCAL_TRANSPORT=false`, `DB_SSLMODE=require` (or `verify-full`), real SMTP settings (`MAILER_TLS=starttls` or `implicit`), and real TLS certs mounted at `/etc/nginx/certs/{tls.crt,tls.key}` on `proxy`.

## 2. Standard Release (`deploy/release.sh`)

Run from the repo checkout on the host (omit `--local` in real production; pass `--local` only on a workstation with local Mailpit):
```sh
deploy/release.sh --env-file deploy/.env.prod --base-url https://<your-domain>
```
`release.sh` executes the 6-step sequence:
1. **Build:** Builds `event-platform:<sha>` cleanly (`--locked`). Also builds `postgres`/`proxy`: a cached no-op unless `deploy/postgres` or `deploy/nginx` changed, in which case the DB or proxy container is recreated and restarts under the same `INFRA_TAG`. Schedule releases that touch those directories as maintenance, and bump `INFRA_TAG` for them.
2. **DB & Grants:** Starts Postgres if needed, runs `migrate` (`db migrate` as `app_owner`), bootstraps `loco_queue.pg_loco_queue` via `worker` on a brand-new database (`previous` empty), then runs `db-grants` (`deploy/postgres/harden.sql`).
3. **Doctor:** Runs `doctor --environment production` as `app_owner` DB / `app_queue` queue; aborts release before touching live traffic if anything fails.
4. **Worker:** Force-recreates the single `worker` replica (`stop_grace_period: 30s`).
5. **API & Proxy:** Force-recreates `api` and waits for `/_readiness` 200, ensures `proxy` is healthy, and runs `nginx -s reload` so nginx resolves the new `api` container IP immediately.
6. **Smoke & Ops:** Runs `deploy/smoke.sh`. Afterward, verify health:
   ```sh
   docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod \
     --profile tools run --rm --no-deps api task ops_report
   ```

## 3. Rollback Procedure

Never auto-run `down` migrations against a live production database; `expand -> migrate -> contract` ensures the prior code revision stays compatible with the newly expanded schema.

1. Record the previous image tag printed at the top of `release.sh` (`previous api image: event-platform:<prev_sha>`), or run `git checkout <prev_sha>`.
2. Set `IMAGE_TAG=<prev_sha>` and roll back `worker`, `api`, and `proxy`:
   ```sh
   export IMAGE_TAG=<prev_sha>
   docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod \
     up -d --no-deps --force-recreate worker
   docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod \
     up -d --no-deps --force-recreate --wait api
   docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod \
     exec -T proxy nginx -s reload
   ```
3. Run `deploy/smoke.sh https://<your-domain>` and `api task ops_report`.
4. Only if a bad release corrupted data rather than code, restore from the pre-release dump per `docs/runbooks/db-restore.md`.
