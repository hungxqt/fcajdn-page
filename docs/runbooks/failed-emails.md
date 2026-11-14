# Runbook: Failed Notification & Auth Emails

Use this runbook when `ops_report` triggers `email_failed_1h_gt_5pct` or `email_pending_stale_1h_gt_0`, or when `deploy/monitoring/queries.sql` shows growing `email_notifications` rows in `failed` or overdue `pending`.

## 1. Triage (Read-Only)

1. Run the monitoring summary (no PII in output):
   ```sh
   docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod exec -T \
     postgres psql -U app_owner -d event_platform < deploy/monitoring/queries.sql
   ```
   Or query the admin endpoints (#43 summary, #44 list) with an admin JWT:
   - `GET /api/v1/admin/events/<event_id>/notification-summary`
   - `GET /api/v1/admin/email-notifications?status=failed&page=1&per_page=50`
     (Returns masked emails `l***@example.com`, `attempts`, `last_error_code`, and `last_error`.)
2. Check worker logs for structured SMTP errors (`outcome`, `error_code`, `email_notification_id`):
   ```sh
   docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod logs --tail=200 worker \
     | jq 'select(.fields.outcome == "retry" or .fields.outcome == "failed" or .fields.error_code != null)'
   ```

## 2. Classify by `last_error_code`

| `last_error_code` | Likely Cause | Action |
|---|---|---|
| `smtp_auth` / `config` | Wrong `MAILER_USER`, `MAILER_PASSWORD`, `MAILER_TLS`, or SES IAM policy | Fix SMTP credentials in env file, restart `worker` and `api`, run `doctor --environment production`, then retry failed rows. |
| `throttled` / SMTP `4xx` | SES sandbox limit or rate quota exceeded | Confirm SES production access & sending quota (Q16). Keep `max_sends_per_second` below provider limit. Wait for `email_notification_sweep` backoff or bulk-retry below. |
| `timeout` / `outcome_unknown` | Slow SMTP server or worker killed mid-send | Inspect provider dashboard to avoid sending duplicates unnecessarily. Note row-level idempotency stopped before terminal failure; check `last_error` before resetting. |
| `smtp_permanent_5xx` | Hard bounce / invalid address | Do not blindly retry; inspect if caused by domain DNS/DKIM misconfiguration first. |

## 3. Recover Stale or Abandoned Rows

### Single Row via Admin API (#45)
For an individual failed email notification:
```sh
curl -fsS -X POST "https://<host>/api/v1/admin/email-notifications/<notification_pid>/retry" \
  -H "Authorization: Bearer <admin-jwt>"
```

### Bulk Retry via SQL (as `app_owner` or `app_runtime`)
Only after fixing the root SMTP/DNS/quota issue, re-queue transient `failed` rows (leave permanently bounced addresses alone):
```sql
UPDATE email_notifications
   SET status = 'pending',
       attempts = 0,
       available_at = now(),
       queued_at = NULL,
       failed_at = NULL,
       lease_token = NULL,
       lease_expires_at = NULL,
       last_error = NULL,
       last_error_code = NULL,
       updated_at = now()
 WHERE status = 'failed'
   AND last_error_code IN ('throttled', 'smtp_transient', 'connect_error')
   AND failed_at > now() - interval '24 hours';
```
Then run the sweep manually (or wait up to 1 minute for the scheduler):
```sh
docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod \
  --profile tools run --rm --no-deps api task email_notification_sweep
```

## 4. Verify Recovery
Confirm `ops_report` returns healthy (`healthy: true`, exit 0):
```sh
docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod \
  --profile tools run --rm --no-deps api task ops_report
```
Never paste unmasked recipient emails, tokens, or SMTP credentials into tickets or logs.
