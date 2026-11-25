# Runbook: Failed Notification & Auth Emails

Use this runbook when `ops_report` triggers `email_failed_1h_gt_5pct` or `email_pending_stale_1h_gt_0`, or when `deploy/monitoring/queries.sql` shows growing `email_notifications` rows in `failed` or overdue `pending`.

`email_notifications` covers **12 notification types** across two delivery families (all honoring the `v1.6` `require_email_ownership_for_event_emails` policy), alongside **5 `AuthEmailWorker` authentication email kinds** (`verification`, `password_reset`, `email_ownership`, and Wave 2 `v1.11` `email_change_confirm` & `email_change_notice`):
1. **Opt-in marketing broadcast (1 type — honors `notification_preferences` and includes RFC 8058 unsubscribe):**
   - `event_published` (`outbox_events.event_type = 'event.published'`)
2. **Transactional event, participant & ops lifecycle emails (11 types — ignore marketing preferences, omit unsubscribe links, never embed `online_url`, `review_note`, `grant_reason`, `cancellation_reason`, or applicant `reason`):**
   - **Keyset fan-out (4 types):**
     - `event_cancelled` (`event.cancelled` — active `registered`, `approved`, `pending`, `revision_requested` participants when `API-35` cancels a published event)
     - `event_schedule_changed` (`event.schedule_changed` — confirmed `attendee/registered` and `speaker/approved` participants when `API-32` changes material time/venue fields on a published future event, fenced by `events.schedule_revision`)
     - `event_reminder_24h` (`event.reminder_24h` — confirmed `attendee/registered` and `speaker/approved` participants enqueued by scheduled task `enqueue_event_reminders` within `(now + 60m, now + 24h]` or manually via `API-105`)
     - `admin_finalize_reminder` (`admin.finalize_reminder` — active verified `admin` accounts reminded once after `registration_closes_at` while `pending` attendee applications remain and the event is not finalized; enqueued by `enqueue_finalize_reminders`; zero applicant PII)
   - **Single-recipient transactional (7 types):**
     - `attendee_application_received` (`attendee_application.received`)
     - `attendee_application_reviewed` (`attendee_application.reviewed`)
     - `attendee_registration_revoked` (`attendee_registration.revoked`)
     - `speaker_submission_received` (`speaker_submission.received`)
     - `speaker_submission_reviewed` (`speaker_submission.reviewed`)
     - `speaker_submission_revoked` (`speaker_submission.revoked`, `v1.11` — informs speaker when Admin revokes an approved talk via `API-98`)
     - `speaker_submission_revision_requested` (`speaker_submission.revision_requested`, `v1.11` — informs speaker when Admin requests proposal revisions via `API-99`, deduplicated per `revision_count`)

## 1. Triage (Read-Only)

1. Run the monitoring summary (no PII in output):
   ```sh
   docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod exec -T \
     postgres psql -U app_owner -d event_platform < deploy/monitoring/queries.sql
   ```
   Or query the admin endpoints (`API-37` summary for `event_published` fan-out, `API-47` list across all 12 types, and `API-101` `/admin/health` snapshot) with an authenticated admin session cookie (`-b cookies.txt` obtained after `GET /api/v1/auth/csrf` + `POST /api/v1/auth/login` with `Origin` and `X-CSRF-Token`):
   - `GET /api/v1/admin/events/<event_id>/notification-summary` *(scoped to `event_published` broadcast metrics)*
   - `GET /api/v1/admin/email-notifications?status=failed&page=1&page_size=50` *(omitting `status` defaults to `failed`; pass `status=all` to inspect `pending`, `sending`, `sent`, `failed`, and `skipped` together, and optional `notification_type=<type>` to filter any of the 12 types; returns masked emails `l***@example.com`, `attempts`, `skipped_reason`, `last_error_code`, and `last_error`.)*
2. **Terminal `skipped` rows (`status = 'skipped'`) — DO NOT AUTO-RETRY BLINDLY:**
   Rows marked `status = 'skipped'` are intentional pre-SMTP guards evaluated by `SendEmailNotificationWorker::recheck_and_render` and are never auto-replayed by background sweeps (an Admin may intentionally re-send an individual row via `API-106` `/resend` **only** after the underlying eligibility precondition is satisfied):

   | `skipped_reason` | Triggering Condition | Applies To |
   |---|---|---|
   | `event_not_published` | Event is no longer `'published'` at send time | All types **except** `event_cancelled` (expects `'cancelled'`) |
   | `event_status_changed` | Event status is not `'cancelled'` when attempting to send cancellation notice | `event_cancelled` |
   | `event_already_started` | `events.starts_at <= now()` reached before SMTP send | `event_schedule_changed`, `event_reminder_24h`, `speaker_submission_revision_requested` |
   | `event_ended` | `events.ends_at <= now()` reached before SMTP send (ticket no longer eligible) | `attendee_application_reviewed`, `speaker_submission_reviewed` (`approved`) |
   | `superseded_schedule_revision` | `events.schedule_revision` advanced past the email's revision due to a newer schedule/venue edit | `event_schedule_changed` |
   | `application_status_changed` | Attendee application left expected state (`pending`, `registered`, `rejected`) before send | `attendee_application_received`, `attendee_application_reviewed`, `attendee_registration_revoked` |
   | `finalize_backlog_cleared` | No `pending` attendee applications remain on the event before send | `admin_finalize_reminder` |
   | `submission_status_changed` | Speaker proposal left expected state (`'pending'`, reviewed decision, `'revoked'`, or `'revision_requested'` with matching `revision_count`) before send | `speaker_submission_received`, `speaker_submission_reviewed`, `speaker_submission_revoked`, `speaker_submission_revision_requested` |
   | `participation_status_changed` | Recipient cancelled/withdrew and no longer holds an eligible participation on the event | `event_cancelled`, `event_schedule_changed`, `event_reminder_24h` |
   | `opted_out` | User disabled `event_published` marketing preference before send | `event_published` only |
   | `user_inactive` | User is `suspended`/`deactivated` or lacks `email_verified_at` | All 12 types |
   | `email_ownership_unproven` | `require_email_ownership_for_event_emails = true` (`v1.6`) and `email_ownership_verified_at IS NULL` | All 12 types (never auto-replayed by background workers even if policy is later disabled or user later proves ownership) |

3. Check worker logs for structured SMTP errors (`outcome`, `error_code`, `email_notification_id`):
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
| `missing_event_ticket` | Approved attendee/speaker participation has no `event_tickets` row (invariant violation; worker refused to mint or send un-ticketed email) | Run `cargo loco task backfill_event_tickets` (with `dry_run:true` then live) to repair ticket issuance, verify DB approval integrity, and then resend via `API-48` / `API-106`. |
| `render_error` | Mail could not be built, QR encoding failed, or the mailer is not configured | Fix the template, ticket invariant, or mailer config, then retry. Do not retry blindly. |
| `smtp_permanent` / `invalid_address` | Hard bounce, invalid recipient, or DNS/DKIM problem at the provider | Do not blindly retry. Check domain DNS/DKIM first; leave bad addresses alone. |

## 3. Recover Stale or Abandoned Rows

### Single Row Retry (`API-48`) or Manual Resend / Dispatch (`API-103..106`, Wave 2 `v1.11`)
- **Failed-only retry (`API-48`)**:
  *(First fetch `csrf=$(curl -fsS -b cookies.txt -c cookies.txt "https://<host>/api/v1/auth/csrf" | jq -r .csrf_token)`)*
  ```sh
  curl -fsS -X POST "https://<host>/api/v1/admin/email-notifications/<notification_pid>/retry" \
    -b cookies.txt \
    -H "Origin: https://<host>" \
    -H "X-CSRF-Token: $csrf"
  ```
- **Manual resend of `sent`, `failed`, or newly eligible `skipped` rows (`API-106`, `/admin/notifications` `"Gửi lại"`)**:
  ```sh
  curl -fsS -X POST "https://<host>/api/v1/admin/email-notifications/<notification_pid>/resend" \
    -b cookies.txt \
    -H "Origin: https://<host>" \
    -H "X-CSRF-Token: $csrf"
  ```
  `API-106` synchronously validates live DB state and `v1.6` ownership/opt-in rules (`409` if still ineligible), reuses any existing eligible ticket QR without minting new tickets, and automatically mints a fresh `Message-ID` when re-sending a previously `sent` row so Gmail/Exchange delivers the new copy instead of deduplicating it.
- **Template preview, `[TEST]` SMTP test send, and operational manual dispatch (`API-103..105`, `ManualEmailModal` in `/admin/notifications`, `/admin/users/:id`, `/admin/events/:id`)**:
  - `POST /api/v1/admin/emails/preview` (`API-103`) & `POST /api/v1/admin/emails/send-test` (`API-104`, restricted to active Admin recipients in production when `settings.admin_manual_email.test_allow_any_recipient = false`) verify Tera rendering, demo QR generation (`DEMO-NOTV-ALID-QR00-PRVW` / `PREVIEW-NOT-A-VALID-TICKET`, always rejected by live `API-71` check-in), and live multipart inline SMTP connectivity without touching `event_tickets`.
  - `POST /api/v1/admin/emails/dispatch` (`API-105`) dispatches operational auth emails (bumping generation + enqueueing `AuthEmailWorker` with zero raw token exposure) or event/participation emails after verifying live DB state preconditions.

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

## 5. Curated Registration Mail Checks

The live e-mail catalogue is the **12 types** listed at the top of this runbook (`event_published`, `attendee_application_received`, `attendee_application_reviewed`, `attendee_registration_revoked`, `speaker_submission_received`, `speaker_submission_reviewed`, `speaker_submission_revoked`, `speaker_submission_revision_requested`, `event_cancelled`, `event_schedule_changed`, `event_reminder_24h`, `admin_finalize_reminder`). The waiting-list, speaker-fallback, extra-slot and stalled-alert types (`waitlist_joined`, `waitlist_promoted`, `speaker_fallback_unavailable`, `extra_slot_allocated`, `admin_stalled_pending_alert`) are retired: the application never produces them, and the Phase 1 wipe removed all old rows. If such a row ever appears (for example after restoring a pre-cutover backup), do **not** retry or resend it.

- **Rejection mails are deferred.** Rejecting an application is silent. At finalize, the system sets `attendee_applications.rejection_notified_at` and enqueues one `attendee_application.reviewed` (decision `rejected`) outbox row per rejected application that has no notification yet. The applicant sees `rejected` only after that timestamp is set; delivery then follows the normal outbox and `email_notifications` path. Never reset `rejection_notified_at` to "re-trigger" a mail: use the retry (`API-48`) or resend (`API-106`) operations on the existing `email_notifications` row.
- **Expected skips.** A rejection mail is skipped with `application_status_changed` if the person was re-admitted by an Admin manual add before sending (the stale mail is suppressed on purpose), or if the application left `rejected`. An `admin_finalize_reminder` is skipped with `finalize_backlog_cleared` once no `pending` application remains.
- **Revoke mails** (`attendee_registration_revoked`) are sent immediately when an Admin revokes a `registered` attendee; they use their own wording and never reuse the rejection or approval template.
- **Never** change an application status to simulate successful delivery, and never copy `review_note` or private speaker notes into a ticket or an unrelated mail.
- After the curated cutover, if a mail is missing, check the outbox row first (`stuck-outbox.md`), then `email_notifications` by `notification_type` for the 12 types above.
