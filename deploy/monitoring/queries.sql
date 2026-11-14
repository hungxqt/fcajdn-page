-- Operational monitoring & reconciliation queries (design 10.10, 19.3).
-- Run as `app_owner` (which has read access to both `public` and `loco_queue`, and
-- `search_path = public, loco_queue`). Read-only; takes no locks.

-- 1. Outbox backlog & oldest unfinished age [Target: oldest_unfinished_age_secs <= 600 (10m); failed = 0]
SELECT
  COUNT(*) FILTER (WHERE status = 'pending')    AS outbox_pending,
  COUNT(*) FILTER (WHERE status = 'processing') AS outbox_processing,
  COUNT(*) FILTER (WHERE status = 'processed')  AS outbox_processed,
  COUNT(*) FILTER (WHERE status = 'failed')     AS outbox_failed,
  COALESCE(
    EXTRACT(EPOCH FROM (now() - MIN(created_at) FILTER (WHERE status IN ('pending', 'processing'))))::bigint,
    0
  ) AS oldest_unfinished_age_secs
FROM outbox_events;

-- 2. Email notifications health & 1h failure ratio [Target: failed_last_1h <= 5% of sent_last_1h; pending_older_than_1h = 0]
SELECT
  COUNT(*) FILTER (WHERE status = 'pending') AS email_pending,
  COUNT(*) FILTER (WHERE status = 'sending') AS email_sending,
  COUNT(*) FILTER (WHERE status = 'sent'   AND sent_at   > now() - interval '1 hour') AS sent_last_1h,
  COUNT(*) FILTER (WHERE status = 'failed' AND failed_at > now() - interval '1 hour') AS failed_last_1h,
  COUNT(*) FILTER (WHERE status = 'pending' AND created_at < now() - interval '1 hour') AS pending_older_than_1h,
  COUNT(*) FILTER (
    WHERE last_error_code IN ('timeout', 'outcome_unknown')
      AND updated_at > now() - interval '1 hour'
  ) AS outcome_unknown_last_1h
FROM email_notifications;

-- 3. pg_loco_queue backlog & failed jobs [Target: backlog_older_than_5m = 0; queue_failed = 0]
SELECT
  COUNT(*) FILTER (WHERE status = 'queued')     AS queue_queued,
  COUNT(*) FILTER (WHERE status = 'working')    AS queue_working,
  COUNT(*) FILTER (WHERE status = 'completed')  AS queue_completed,
  COUNT(*) FILTER (WHERE status = 'failed')     AS queue_failed,
  COUNT(*) FILTER (WHERE status = 'queued' AND run_at < now() - interval '5 minutes') AS backlog_older_than_5m
FROM pg_loco_queue;

-- 4. Expired leases (> 5 min [Target: 0]; scheduler/worker stall indicator)
SELECT
  (SELECT COUNT(*) FROM outbox_events
    WHERE status = 'processing' AND lease_expires_at < now() - interval '5 minutes') AS expired_outbox_leases_5m,
  (SELECT COUNT(*) FROM email_notifications
    WHERE status = 'sending' AND lease_expires_at < now() - interval '5 minutes') AS expired_email_leases_5m;

-- 5. Active processing outbox fan-out progress [Alert if stalled across 10m samples]
SELECT
  id AS outbox_id,
  event_type,
  aggregate_id AS event_id,
  attempts,
  fanout_cursor,
  fanout_upper_bound,
  recipients_created,
  updated_at
FROM outbox_events
WHERE status = 'processing'
ORDER BY id;

-- 6. Section 19.3 invariants [Target: 0 across all three counts]
SELECT
  (SELECT COUNT(*) FROM (
     SELECT e.id
     FROM events e
     LEFT JOIN event_registrations r ON r.event_id = e.id
     GROUP BY e.id
     HAVING e.registered_count <> COUNT(r.id) FILTER (WHERE r.status = 'registered')
   ) AS drift) AS registration_counter_drift,
  (SELECT COUNT(*) FROM events e
    WHERE e.status IN ('published', 'cancelled', 'completed')
      AND e.published_at > now() - interval '30 days'
      AND NOT EXISTS (
        SELECT 1 FROM outbox_events o WHERE o.dedupe_key = 'event.published:' || e.id::text
      )) AS published_without_outbox,
  (SELECT COUNT(*) FROM users u
    WHERE u.role = 'speaker'
      AND NOT EXISTS (
        SELECT 1 FROM speaker_profiles p WHERE p.user_id = u.id
      )) AS speaker_without_profile;
