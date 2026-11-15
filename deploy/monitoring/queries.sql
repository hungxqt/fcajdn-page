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

-- 3. pg_loco_queue backlog & failed jobs [Target: backlog_older_than_5m = 0; queue_failed_1h <= 3]
-- Alert on queue_failed_1h only (design 10.10: abnormal increase). queue_failed_total is every
-- failed job still retained (Loco failed_days: 30); informational, clear it with `jobs purge`.
SELECT
  COUNT(*) FILTER (WHERE status = 'queued')     AS queue_queued,
  COUNT(*) FILTER (WHERE status = 'processing') AS queue_processing,
  COUNT(*) FILTER (WHERE status = 'completed')  AS queue_completed,
  COUNT(*) FILTER (WHERE status = 'failed' AND updated_at > now() - interval '1 hour') AS queue_failed_1h,
  COUNT(*) FILTER (WHERE status = 'failed')     AS queue_failed_total,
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
     LEFT JOIN event_participations r ON r.event_id = e.id AND r.participation_type = 'attendee'
     GROUP BY e.id
     HAVING e.registered_count <> COUNT(r.id) FILTER (WHERE r.status = 'registered')
   ) AS drift) AS registration_counter_drift,
  (SELECT COUNT(*) FROM events e
    WHERE e.status IN ('published', 'cancelled', 'completed')
      AND e.published_at > now() - interval '30 days'
      AND NOT EXISTS (
        SELECT 1 FROM outbox_events o WHERE o.dedupe_key = 'event.published:' || e.id::text
      )) AS published_without_outbox,
  (SELECT COUNT(*) FROM (
     SELECT e.id
     FROM events e
     LEFT JOIN event_participations r ON r.event_id = e.id AND r.participation_type = 'speaker'
     GROUP BY e.id
     HAVING e.approved_speaker_count <> COUNT(r.id) FILTER (WHERE r.status = 'approved')
   ) AS speaker_drift) AS approved_speaker_count_drift;

-- 7. Fan-out completeness (design 19.3, fifth query) [INFORMATIONAL ONLY: not an alert]
-- Processed outbox rows whose id range still has an eligible user without an email_notifications
-- row. Users/preferences can commit or change after the batch that covered them ran (10.5.1), so
-- a non-empty result needs a look but is not necessarily a defect. Returns ids only.
SELECT o.id AS outbox_id, p.user_id
  FROM outbox_events o
  JOIN notification_preferences p
    ON p.notification_type = 'event_published' AND p.email_enabled
   AND p.user_id <= o.fanout_upper_bound AND p.consented_at < o.created_at
  JOIN users u ON u.id = p.user_id AND u.status = 'active' AND u.email_verified_at IS NOT NULL
 WHERE o.event_type = 'event.published' AND o.status = 'processed'
   AND NOT EXISTS (SELECT 1 FROM email_notifications n
                    WHERE n.dedupe_key = 'event_published:' || o.aggregate_id::text || ':' || p.user_id::text);

-- 8. Speaker submission files operational health & section 19.3.2 invariants (v1.3, design 10.10 & 19.3.2) [Target: 0 across all counts]
SELECT
  (SELECT COUNT(*) FROM speaker_submission_files
    WHERE status = 'pending'
      AND upload_expires_at + interval '1 hour' < now() - interval '15 minutes') AS stale_pending_uploads,
  (SELECT COUNT(*) FROM speaker_submission_files
    WHERE status IN ('superseded', 'rejected', 'expired', 'deleted')
      AND object_deleted_at IS NULL
      AND ended_at < now() - interval '1 hour') AS unpurged_ended_files_1h,
  (SELECT COUNT(*) FROM speaker_submission_files
    WHERE status IN ('superseded', 'rejected', 'expired', 'deleted')
      AND object_deleted_at IS NULL
      AND greatest(ended_at, upload_expires_at) < now() - interval '24 hours') AS unpurged_ended_files_24h,
  (SELECT COUNT(*) FROM speaker_submission_files f
    JOIN speaker_submissions s ON s.id = f.submission_id
    JOIN event_participations p ON p.id = s.participation_id
    WHERE f.uploaded_by <> p.user_id
       OR f.object_key <> 'submission-files/' || f.pid::text) AS file_ownership_or_key_violation,
  (SELECT COUNT(*) FROM speaker_submission_files f
    JOIN speaker_submissions s ON s.id = f.submission_id
    JOIN event_participations p ON p.id = s.participation_id
    JOIN events e ON e.id = p.event_id
    WHERE f.status = 'active'
      AND ((p.status = 'rejected'  AND s.reviewed_at  < now() - interval '31 days')
        OR (p.status = 'withdrawn' AND p.cancelled_at < now() - interval '31 days')
        OR (e.status = 'cancelled' AND e.cancelled_at < now() - interval '31 days'))) AS overdue_retention_active_files;
