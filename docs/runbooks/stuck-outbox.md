# Runbook: Stuck Outbox & Stalled Queue

Use this runbook when `ops_report` fails with `outbox_oldest_unfinished_gt_600s`, `outbox_failed_gt_0`, `expired_outbox_leases_gt_0`, `queue_backlog_5m_gt_0`, or `queue_failed_gt_0`.

## 1. Check Worker & Scheduler Liveness

Exactly one `worker` replica must be running `start --worker --scheduler`:
```sh
docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod ps worker
docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod logs --tail=100 worker | jq .
```
Look for minute-by-minute `outbox_sweep finished` and `email_notification_sweep finished` events.
- If `worker` is down or restarted repeatedly, start/recreate it:
  ```sh
  docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod up -d --no-deps --force-recreate worker
  ```
- **Important (`QUEUE_URL` invariant, review-a m11):** `QUEUE_URL` in both `api` and `worker` must always connect as `app_queue` (whose `search_path = loco_queue`). Never point `QUEUE_URL` at `app_owner`, or Loco will silently create a duplicate `pg_loco_queue` table in `public` and jobs enqueued by `api` will not match `worker`.

## 2. Inspect Stuck Outbox Rows & Queue Backlog

Run monitoring queries as `app_owner`:
```sh
docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod exec -T \
  postgres psql -U app_owner -d event_platform < deploy/monitoring/queries.sql
```
Check query #1 (`outbox_events`), #3 (`pg_loco_queue`), #4 (`expired_*_leases_5m`), and #5 (fan-out cursor progress).

### Case A: `processing` Row with Expired Lease (`expired_outbox_leases_5m > 0`)
A worker crashed mid-fan-out, or the scheduler stopped calling `outbox_sweep`. Verify `worker` is healthy, then run the sweep immediately:
```sh
docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod \
  --profile tools run --rm --no-deps api task outbox_sweep
```
`outbox_sweep` reclaims rows whose `lease_expires_at < now()`, increments `attempts`, and resumes keyset fan-out safely from `fanout_cursor` without creating duplicate `email_notifications` (Q13 idempotency via `dedupe_key = 'event_published:' || event_id || ':' || user_id`).

### Case B: `outbox_events` in `failed` State (`outbox_failed > 0`)
The outbox row exhausted `outbox_max_attempts` (6). Inspect `last_error` first:
```sql
SELECT id, event_type, aggregate_id, attempts, fanout_cursor, fanout_upper_bound, last_error, failed_at
FROM outbox_events
WHERE status = 'failed'
ORDER BY id;
```
After resolving the underlying DB issue (for example lock contention or statement timeout), re-arm the row while preserving `fanout_cursor` so already-inserted recipients are skipped cleanly:
```sql
UPDATE outbox_events
   SET status = 'pending',
       attempts = 0,
       available_at = now(),
       queued_at = NULL,
       failed_at = NULL,
       lease_token = NULL,
       lease_expires_at = NULL,
       last_error = NULL,
       updated_at = now()
 WHERE id = <outbox_id> AND status = 'failed';
```
Then run `outbox_sweep` as shown above.

### Case C: `pg_loco_queue` Failed Jobs (`queue_failed > 0`)
Notification workers use DB-managed retries (`max_retries = 0` in Loco), so a `pg_loco_queue` `failed` row means the worker panicked or lost Postgres connectivity while writing failure state. Check worker logs for panics, verify `DB_MAX_CONNECTIONS` / `QUEUE_MAX_CONNECTIONS`, restart `worker` if wedged, and trigger `outbox_sweep` / `email_notification_sweep` — the DB sweep will enqueue fresh jobs for any unfinished DB rows.

## 3. Verify Recovery
Run `ops_report` and confirm `healthy: true` (exit code 0).
