# ChatOps Webhooks Operations Runbook (`P3-F03`)

## Overview

The Organizer ChatOps Webhooks integration dispatches outbound operational alerts to Discord, Slack, and Telegram (`api.telegram.org`) using an isolated background worker queue (`chatops_deliveries`), encrypted secrets at rest (`chatops_endpoints.encrypted_secret`), strict egress SSRF protection, and a configurable circuit breaker (`max_consecutive_permanent_failures = 10` by default).

All outbound payloads omit personal attendee and speaker data (no names, emails, or submission prose).

---

## 1. Environment Variables & Encryption Key Management

| Variable | Required When | Description |
|---|---|---|
| `CHATOPS_ENABLED` | Production (`false` by default) | Set `"true"` to enable webhook dispatch and admin UI actions. |
| `CHATOPS_ENCRYPTION_KEY` | `CHATOPS_ENABLED=true` | 32-byte AES-256-GCM symmetric master key (`64` lowercase hex chars or standard 44-char base64 encoding 32 bytes). |

### Generating a Master Key

```sh
openssl rand -hex 32
```

In production, `production_guard.rs` blocks boot if `CHATOPS_ENABLED=true` while `CHATOPS_ENCRYPTION_KEY` is blank, malformed, shorter than 32 bytes, repeated-byte dummy data, or reused across settings.

### Rotating `CHATOPS_ENCRYPTION_KEY`

1. Put ChatOps into maintenance pause or schedule a brief window (`CHATOPS_ENABLED=false` stops new queueing/dispatch while retaining endpoint rows).
2. Alternatively, have admins re-save rotated webhook URLs / bot tokens in `/admin/chatops` **after** updating `CHATOPS_ENCRYPTION_KEY` in secrets manager and restarting app/worker pods (`secret_version` tracks rotation count).
3. Wait until `chatops_deliveries` has zero `delivering` rows (`SELECT count(*) FROM chatops_deliveries WHERE status = 'delivering'`) before restarting pods with a new key.

---

## 2. Outbound Firewall / Egress Requirements

Application and worker containers initiate outbound **HTTPS (TCP 443)** connections **without following HTTP redirects** exclusively to the following provider hosts:

- **Discord**: `discord.com:443`, `discordapp.com:443` (`/api/webhooks/*`)
- **Slack**: `hooks.slack.com:443` (`/services/*`)
- **Telegram**: `api.telegram.org:443` (`/bot<token>/sendMessage`)

All private RFC1918, loopback (`127.0.0.0/8`, `::1`), link-local / cloud metadata (`169.254.0.0/16`, `fe80::/10`), CGNAT (`100.64.0.0/10`), and IPv6 ULA (`fc00::/7`) ranges are unconditionally rejected by `egress_guard.rs` both at save time and via DNS pinning (`resolve_to_addrs`) immediately before TLS connect.

If using a strict egress proxy or VPC firewall allowlist, permit TCP 443 to the three hostnames above and keep outbound HTTP port 80 denied.

---

## 3. Onboarding Providers

### Discord

1. In Discord channel settings, open **Integrations → Webhooks → New Webhook**.
2. Copy the webhook URL (`https://discord.com/api/webhooks/<id>/<token>`).
3. In `/admin/chatops`, select **Discord**, choose scope (`Global` or a single event), paste the webhook URL, select alert triggers, and click **Send test ping**.

### Slack

1. Create a Slack App and enable **Incoming Webhooks** for the target workspace channel.
2. Copy the webhook URL (`https://hooks.slack.com/services/T.../B.../...`).
3. In `/admin/chatops`, select **Slack**, paste the URL, select triggers, and verify with **Send test ping**.

### Telegram

1. Message `@BotFather` to create an organization bot and copy the Bot API token (`<digits>:<secret>`).
2. Add the bot to your target organizer group, supergroup, or channel.
3. Obtain the numeric chat ID (supergroups typically start with `-100...`; for Telegram Forum supergroups, optionally grab the topic `message_thread_id` from a topic link).
4. In `/admin/chatops`, select **Telegram**, enter Bot Token, Chat ID, optional Topic/Thread ID, choose triggers, and click **Send test ping**.

---

## 4. Circuit Breaker Recovery & Delivery Triage

### Automatic Circuit Breaker

- **Permanent HTTP status failures**: Check `settings.chatops.max_consecutive_permanent_failures` (default `10`). Any HTTP `401`, `403`, or `404` status is treated as permanent; `10` consecutive permanent failures (`consecutive_failures >= 10`) pause the endpoint (`is_enabled = false`, `auto_disabled_reason` populated) so broken endpoints cannot clog the queue.
- Transient failures (`429`, `5xx`, TCP/TLS timeouts) retry with exponential backoff up to `max_attempts` (`5` by default).
- Check `/admin/health` (`chatops_auto_disabled_endpoints_gt_0` breach alert) or Prometheus metric `fcaj_chatops_auto_disabled_endpoints`.

### Recovery Steps

1. Verify in the upstream provider (Discord/Slack/Telegram) that the channel or webhook was not revoked or the bot kicked.
2. Open `/admin/chatops`, locate the warning banner, and click **Re-enable & rotate secret**.
3. Paste a new webhook URL or bot token (or keep the existing one if the failure was temporary), ensure **Endpoint enabled** is checked, and click **Save & re-enable**.
4. Click **Send test ping** and confirm HTTP `200`/`204` status in the **Delivery history** tab.

### Delivery Log Queries & Stale Lease Monitoring

- Scheduled task `chatops_sweep` runs every minute (`config/*.yaml`) to reclaim deliveries whose `delivering` lease expired (`lease_seconds = 30`, e.g., worker OOM/restart) and wake pending retries whose `next_attempt_at <= NOW()`.
- Scheduled task `chatops_threshold_sweep` runs every 5 minutes to evaluate queue backlog, stalled applications (`default_stale_pending_hours`, typically 48h), email failure spikes (`5` in 1h default), and RSVP seat-release spikes (`5` in 1h default) using deduplication keys.
- Historical rows older than `60 days` (`delivery_retention_days = 60`) in `chatops_deliveries` are automatically purged in bounded batches by `purge_history`.
- For database-level inspection (read-only):

```sql
SELECT id, endpoint_id, trigger_type, status, attempt_count, http_status, error_code, created_at
FROM chatops_deliveries
WHERE status IN ('pending', 'failed')
ORDER BY created_at DESC
LIMIT 50;
```
