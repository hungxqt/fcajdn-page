# Runbook: Stuck Outbox & Stalled Queue

Use this runbook when `ops_report` fails with `outbox_oldest_unfinished_gt_600s`, `outbox_failed_gt_0`, `expired_outbox_leases_gt_0`, `queue_backlog_5m_gt_0`, `queue_failed_1h_gt_3`, or `queue_table_missing`.

## 1. Check Worker & Scheduler Liveness

Exactly one `worker` replica must be running `start --worker --scheduler`:
```sh
docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod ps worker
docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod logs --no-log-prefix --tail=100 worker | jq .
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
A worker crashed mid-fan-out or mid-dispatch, or the scheduler stopped calling `outbox_sweep`. Verify `worker` is healthy, then run the sweep immediately:
```sh
docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod \
  --profile tools run --rm --no-deps api task outbox_sweep
```
`outbox_sweep` reclaims rows whose `lease_expires_at < now()`, increments `attempts`, and safely resumes:
- For `event.published` (`aggregate_type = 'event'`): resumes keyset fan-out from `fanout_cursor` without creating duplicate `email_notifications` (Q13 idempotency via `dedupe_key = 'event_published:' || event_id || ':' || user_id`).
- For participant/admin keyset fan-outs (`v1.9` `event.cancelled`, `event.schedule_changed`, `event.reminder_24h` keyed on `event_participations.id`, and `admin.finalize_reminder` keyed on `users.id`): resumes from `fanout_cursor` idempotently via `ON CONFLICT (dedupe_key) DO NOTHING`.
- For single-recipient transactional types (`v1.4` `attendee_application.*`, `v1.9` `speaker_submission.received` & `reviewed`, and `v1.11` `speaker_submission.revoked` & `speaker_submission.revision_requested`; `fanout_upper_bound IS NULL`): inserts or skips idempotently via `dedupe_key` and sends no email if the live entity state changed before dispatch.

### Case B: `outbox_events` in `failed` State (`outbox_failed > 0`)
The outbox row exhausted `outbox_max_attempts` (6) or failed permanently (`unknown_event_type`, e.g. an older worker binary claimed a `attendee_application.*` row before upgrade per `V58`). Inspect `last_error` first (do not log or copy any user PII):
```sql
SELECT id, event_type, aggregate_type, aggregate_id, attempts, fanout_cursor, fanout_upper_bound, last_error, failed_at
FROM outbox_events
WHERE status = 'failed'
ORDER BY id;
```
After resolving the underlying DB or worker-version issue (for example upgrading `worker` for `unknown_event_type`, or fixing lock contention / statement timeout), re-arm the row while preserving `fanout_cursor` so already-inserted recipients are skipped cleanly:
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

### Case C: `pg_loco_queue` Failed Jobs (`queue_failed_1h_gt_3`)
`ops_report` breaches only when more than 3 jobs failed within the last hour (design 10.10: an abnormal increase). Older failed jobs stay in the table for 30 days (`failed_days`) and are shown as `queue_failed_total`, informational only.

Typical causes:
- `AuthEmailWorker` (`max_retries` 3, backoff 30 s) exhausted its retries during an SMTP outage or bad SMTP credentials. This is expected behaviour, not a worker defect.
- For outbox/email notification jobs (Loco `max_retries = 0`, DB-managed retries), a `failed` row means the worker panicked or could not write failure state to Postgres. Check worker logs for panics and DB connectivity, and verify `DB_MAX_CONNECTIONS` / `QUEUE_MAX_CONNECTIONS`.

Triage, then recover with the Loco 1.3.1 `jobs` CLI (it reads `QUEUE_URL`, so run it as `api` with the production environment; `jobs --help` lists every flag):
```sh
# 1. Fix the cause first (SMTP credentials, DB connectivity), restart the worker if wedged.
# 2. Re-run the failed jobs (all of them, or one with --id <job-id>):
docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod \
  --profile tools run --rm --no-deps api jobs retry --environment production
# 3. Or give up on old failures: archive, then delete failed jobs older than N days:
docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod \
  --profile tools run --rm --no-deps api jobs purge --status failed --max-age 1 --environment production
```
`retry` moves `failed` jobs back to `queued`; `purge --status failed --max-age <days>` deletes failed jobs older than that many days (add `--dump <file>` to save them first). Retrying an auth email whose token has since expired is harmless: the worker skips stale or ineligible jobs. The DB sweeps (`outbox_sweep`, `email_notification_sweep`) enqueue fresh jobs for any unfinished notification rows.

`queue_table_missing` (production only) means `pg_loco_queue` was not found through `QUEUE_URL`: check that it connects as `app_queue` to the right database (see the `QUEUE_URL` invariant above).

## 3. Verify Recovery

Run `ops_report` and confirm `healthy: true` (exit code 0), or inspect the in-app Admin System Health dashboard at `/admin/health` (`GET /api/v1/admin/ops/health`, `API-101`, which reads `loco_queue.pg_loco_queue` via `QueueMonitorPool` while preserving `app_runtime` vs `app_queue` role isolation).

## 4. Curated Registration Mail Checks

Live outbox event types (12): `event.published`, `event.cancelled`, `event.schedule_changed`, `event.reminder_24h`, `attendee_application.received`, `attendee_application.reviewed`, `attendee_registration.revoked`, `speaker_submission.received`, `speaker_submission.reviewed`, `speaker_submission.revoked`, `speaker_submission.revision_requested`, `admin.finalize_reminder`. The `waitlist.*`, `speaker_fallback.unavailable`, `extra_slot.allocated` and `admin.stalled_pending_alert` values are still allowed by the database CHECK so historical rows stay valid, but the application no longer writes or processes them. An `outbox_events` row of a retired type (only possible after restoring a pre-cutover backup) fails with `unknown_event_type`; leave it failed, do not re-arm it.

Finalize and rejection notifications are queued through the outbox (`attendee_application.reviewed`, one row per un-notified rejected application, written in the finalize transaction; the `admin.finalize_reminder` row comes from the `enqueue_finalize_reminders` task, every 5 minutes). When a finalize or reminder message is missing, inspect its `outbox_events` and `email_notifications` rows using the read-only triage steps above; repair the delivery cause and use the documented retry operation. Do not change an application status to simulate successful delivery. Applicant-facing status stays masked until `rejection_notified_at` is recorded (set by finalize when the mail is enqueued), and internal review notes must never be copied into a public response or an unrelated email.

**Queue purge during the curated cutover.** The Phase 1 migration does not touch `loco_queue.pg_loco_queue`. The release procedure purges the stale `OutboxDispatchWorker` and `SendEmailNotificationWorker` jobs as `app_queue` before migrating (`release.md` section 4.3, step 6). If `queue_backlog_5m_gt_0` appears right after the cutover and the worker logs show jobs for outbox ids that no longer exist, repeat that purge with the worker stopped, then start it; the DB sweeps recreate jobs for rows that really exist.
