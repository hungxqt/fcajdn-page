# Runbook: Failed Notification & Auth Emails

Use this runbook when `ops_report` triggers `email_failed_1h_gt_5pct` or `email_pending_stale_1h_gt_0`, or when `deploy/monitoring/queries.sql` shows growing `email_notifications` rows in `failed` or overdue `pending`. Since v1.4, `email_notifications` includes both broadcast `event_published` notifications and single-recipient transactional emails (`attendee_application_received`, `attendee_application_reviewed`).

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
   Note: rows marked `status = 'skipped'` with `skipped_reason` in `'event_not_published'`, `'application_status_changed'` (applicant withdrew/cancelled or decision changed before dispatch), `'opted_out'`, `'user_inactive'`, or `'email_ownership_unproven'` (when `require_email_ownership_for_event_emails = true` and the user has not proven mailbox ownership) are normal terminal states and must **not** be retried or auto-replayed (even if the user later proves ownership or an admin disables the policy).
2. Check worker logs for structured SMTP errors (`outcome`, `error_code`, `email_notification_id`):
   ```sh
   docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod logs --no-log-prefix --tail=200 worker \
     | jq 'select(.fields.outcome == "retry" or .fields.outcome == "failed" or .fields.error_code != null)'
   ```

## 2. Classify by `last_error_code`

| `last_error_code` | Likely Cause | Action |
|---|---|---|
| `smtp_transient` | Connection, TLS or auth failure, SES throttling (SMTP 4xx), sandbox or quota limits | Check worker logs and provider status. If credentials are wrong (`MAILER_USER`, `MAILER_PASSWORD`, `MAILER_TLS`, SES IAM policy), fix the env file, restart `worker` and `api`, run `doctor --environment production`, then retry. For quota (Q16) keep `max_sends_per_second` below the provider limit; `email_notification_sweep` backs off automatically. |
| `timeout` / `outcome_unknown` | Slow SMTP server, or worker killed mid-send (the provider may have accepted the message) | Inspect the provider dashboard to avoid sending duplicates. Row-level idempotency stopped before terminal failure; check `last_error` before resetting. |
| `lease_expired` | Worker died before sending and attempts ran out | Verify `worker` health, then bulk-retry once it is stable. |
| `render_error` | Mail could not be built, or the mailer is not configured | Fix the template or mailer config, then retry. Do not retry blindly. |
| `smtp_permanent` / `invalid_address` | Hard bounce, invalid recipient, or DNS/DKIM problem at the provider | Do not blindly retry. Check domain DNS/DKIM first; leave bad addresses alone. |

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
   AND last_error_code IN ('smtp_transient', 'lease_expired')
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
