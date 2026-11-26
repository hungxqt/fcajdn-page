-- Operational monitoring & reconciliation queries (design 10.10, 19.3, 19.6, NFR-AV-03).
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

-- 7. Fan-out completeness (design 19.3 + v1.6 7.15 / 19.3.3, fifth query) [INFORMATIONAL ONLY: not an alert]
-- Processed outbox rows whose id range still has an eligible user without an email_notifications
-- row. Users/preferences can commit or change (or an admin can toggle require_email_ownership_for_event_emails)
-- after the batch that covered them ran (10.5.1, 7.15), so a non-empty result needs a look but is not
-- necessarily a defect. Conditions on email_ownership_policies.require_email_ownership_for_event_emails
-- (default true if singleton row id = 1 is absent).
SELECT o.id AS outbox_id, p.user_id
  FROM outbox_events o
  JOIN notification_preferences p
    ON p.notification_type = 'event_published' AND p.email_enabled
   AND p.user_id <= o.fanout_upper_bound AND p.consented_at < o.created_at
  JOIN users u
    ON u.id = p.user_id
   AND u.status = 'active'
   AND u.email_verified_at IS NOT NULL
   AND (
     NOT COALESCE(
       (SELECT ep.require_email_ownership_for_event_emails
          FROM email_ownership_policies ep
         WHERE ep.id = 1),
       true
     )
     OR u.email_ownership_verified_at IS NOT NULL
   )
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
      AND greatest(ended_at, upload_expires_at + interval '3600 seconds') < now() - interval '1 hour') AS unpurged_ended_files_1h,
  (SELECT COUNT(*) FROM speaker_submission_files
    WHERE status IN ('superseded', 'rejected', 'expired', 'deleted')
      AND object_deleted_at IS NULL
      AND greatest(ended_at, upload_expires_at + interval '3600 seconds') < now() - interval '24 hours') AS unpurged_ended_files_24h,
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
        OR (e.status = 'cancelled' AND e.cancelled_at < now() - interval '31 days')
        OR (e.status = 'completed' AND p.status = 'pending' AND e.completed_at < now() - interval '31 days'))) AS overdue_retention_active_files,
  (SELECT COUNT(*) FROM speaker_submission_files
    WHERE status = 'active'
      AND etag IS NULL
      AND completed_at >= COALESCE(
        (SELECT to_timestamp(applied_at) FROM seaql_migrations
          WHERE version = 'm20261118_150000_add_etag_to_speaker_submission_files'),
        'infinity'::timestamptz
      )) AS post_v26_active_without_etag;

-- 9. Section 19.3.6 attendee application invariants (v1.4) [Target: 0 across all four counts]
SELECT
  (SELECT COUNT(*) FROM event_participations p
     LEFT JOIN attendee_applications a ON a.participation_id = p.id
    WHERE p.participation_type = 'attendee' AND a.id IS NULL
      AND p.created_at >= (SELECT to_timestamp(applied_at) FROM seaql_migrations
                            WHERE version = 'm20261401_000001_attendee_applications')) AS attendee_without_application,
  (SELECT COUNT(*) FROM event_participations p
     JOIN attendee_applications a ON a.participation_id = p.id
    WHERE p.participation_type = 'attendee'
      AND ( (p.status = 'pending'    AND (a.reviewed_at IS NOT NULL OR a.reviewed_by IS NOT NULL OR a.review_note IS NOT NULL))
         OR (p.status IN ('rejected', 'revoked') AND (a.reviewed_at IS NULL OR a.review_note IS NULL))
         OR (p.status = 'registered' AND a.reviewed_at IS NULL) )) AS attendee_decision_mismatch,
  (SELECT COUNT(*) FROM attendee_applications a
     JOIN event_participations p ON p.id = a.participation_id
    WHERE a.reviewed_by = p.user_id) AS attendee_self_review,
  (SELECT COUNT(*) FROM (
     SELECT event_id, user_id, participation_type
       FROM event_participations
      WHERE status IN ('registered', 'pending', 'approved')
      GROUP BY event_id, user_id, participation_type
     HAVING count(*) > 1
   ) AS dupes) AS active_participation_duplicates;

-- 10. Pending attendee application queue metrics (v1.4, design 10.14, 19.3.6 (5) & v1.10 FR-FAIR-05)
-- Curated registration: a pending row ages from its submission time (no waiting list or promotion).
-- v1.10: excludes started/past/non-published events and non-active users so historical rows never skew operational age.
SELECT
  COUNT(*) AS pending_application_count,
  MIN(COALESCE(a.submitted_at, p.registered_at)) AS oldest_pending_at,
  COALESCE(
    EXTRACT(EPOCH FROM (now() - MIN(COALESCE(a.submitted_at, p.registered_at))))::bigint,
    0
  ) AS pending_oldest_age_secs
FROM event_participations p
JOIN events e ON e.id = p.event_id
JOIN users u ON u.id = p.user_id
LEFT JOIN attendee_applications a ON a.participation_id = p.id
WHERE p.participation_type = 'attendee'
  AND p.status = 'pending'
  AND e.status = 'published'
  AND e.starts_at > now()
  AND u.status = 'active';

-- 11. Attendee reapplication limit check (v1.4, design 19.3.6 (6)) [INFORMATIONAL ONLY: default limit = 5]
SELECT event_id, user_id, count(*) AS attempts
  FROM event_participations
 WHERE participation_type = 'attendee'
 GROUP BY event_id, user_id
HAVING count(*) > 5;

-- 12. User avatars operational health & section 19.6 / NFR-AV-03 invariants (v1.5) [Target: 0 across all counts]
-- Note (design 19.6): DB-only queries cannot prove missing active objects or late PUTs on already-marked
-- retired objects; run `avatar_cleanup mode:inventory` for storage HEAD/LIST reconciliation with error classification.
SELECT
  (SELECT COUNT(*) FROM (
     SELECT user_id
       FROM user_avatars
      WHERE status = 'active'
      GROUP BY user_id
     HAVING count(*) > 1
   ) AS dup_active) AS duplicate_active_avatars,
  (SELECT COUNT(*) FROM (
     SELECT user_id
       FROM user_avatars
      WHERE status = 'pending'
      GROUP BY user_id
     HAVING count(*) > 1
   ) AS dup_pending) AS duplicate_pending_avatars,
  (SELECT COUNT(*) FROM user_avatars
    WHERE status = 'active'
      AND (activated_at IS NULL OR object_deleted_at IS NOT NULL OR object_key IS NULL)) AS active_missing_activated_or_marked_deleted,
  (SELECT COUNT(*) FROM user_avatars
    WHERE status = 'retired'
      AND (purge_after IS NULL OR retired_at IS NULL OR retired_reason IS NULL)) AS retired_missing_purge_after,
  (SELECT COUNT(*) FROM user_avatars a
     JOIN users u ON u.id = a.user_id
    WHERE (a.object_key IS NULL AND NOT (a.status = 'retired' AND a.retired_reason = 'abandoned'))
       OR (a.object_key IS NOT NULL AND a.object_key <> 'avatars/' || u.pid::text || '/' || a.pid::text || '.webp')) AS avatar_key_or_prefix_violation,
  (SELECT COUNT(*) FROM user_avatars
    WHERE status = 'pending'
      AND upload_expires_at < now() - interval '15 minutes') AS stale_pending_avatars,
  (SELECT COUNT(*) FROM user_avatars
    WHERE status = 'retired'
      AND object_key IS NOT NULL
      AND object_deleted_at IS NULL
      AND purge_after < now() - interval '1 hour') AS retired_unpurged_avatars_1h;

-- 13. Account verification, email ownership & audit parity invariants (v1.5, design 7.14 & 19.6) [Target: 0 across all counts]
-- Legacy/CLI accounts verified before v1.5 have account_verification_method IS NULL and are NOT flagged for missing audits.
SELECT
  (SELECT COUNT(*) FROM users
    WHERE account_verification_method IS NOT NULL
      AND email_verified_at IS NULL) AS method_without_verified_at,
  (SELECT COUNT(*) FROM users
    WHERE email_ownership_verified_at IS NOT NULL
      AND email_verified_at IS NULL) AS ownership_without_account_verified,
  (SELECT COUNT(*) FROM users u
    WHERE u.account_verification_method IS NOT NULL
      AND NOT EXISTS (
        SELECT 1 FROM account_verification_audits a
         WHERE a.target_user_id = u.id
           AND a.event_kind = 'account_verified'
      )) AS missing_account_verified_audit,
  (SELECT COUNT(*) FROM users u
    WHERE u.email_ownership_verified_at IS NOT NULL
      AND NOT EXISTS (
        SELECT 1 FROM account_verification_audits a
         WHERE a.target_user_id = u.id
           AND a.event_kind = 'ownership_established'
      )) AS missing_ownership_established_audit,
  (SELECT COUNT(*) FROM account_verification_audits a
     JOIN users u ON u.id = a.target_user_id
    WHERE (a.event_kind = 'account_verified'
           AND (u.email_verified_at IS NULL
                OR u.account_verification_method IS NULL
                OR a.method <> u.account_verification_method
                OR a.verified_at <> u.email_verified_at
                OR (a.method = 'email_link' AND (a.source <> 'verify_email' OR a.actor_user_id IS NOT NULL))
                OR (a.method = 'admin_manual' AND (a.source <> 'admin_manual' OR a.actor_user_id IS NULL OR a.actor_user_id = a.target_user_id))
                OR (a.method = 'google_oauth' AND (a.source <> 'google_oauth' OR a.actor_user_id IS NOT NULL))))
       OR (a.event_kind = 'ownership_established'
           AND (u.email_ownership_verified_at IS NULL
                OR a.method NOT IN ('email_link', 'google_oauth')
                OR a.verified_at <> u.email_ownership_verified_at
                OR (a.source = 'verify_email' AND (a.actor_user_id IS NOT NULL OR u.account_verification_method IS DISTINCT FROM 'email_link' OR u.email_ownership_verified_at IS DISTINCT FROM u.email_verified_at))
                OR (a.source = 'establish_email_ownership' AND (a.actor_user_id IS NULL OR a.actor_user_id <> a.target_user_id OR a.method <> 'email_link'))
                OR (a.source = 'google_oauth' AND (a.method <> 'google_oauth' OR (a.actor_user_id IS NOT NULL AND a.actor_user_id <> a.target_user_id)))
                OR a.source NOT IN ('verify_email', 'establish_email_ownership', 'google_oauth')))) AS audit_parity_mismatch,
  (SELECT COUNT(*) FROM users
    WHERE (
      email_verified_at IS NOT NULL
      AND email_verification_purpose IS DISTINCT FROM 'email_ownership'
      AND (
        email_verification_token IS NOT NULL
        OR email_verification_sent_at IS NOT NULL
        OR email_verification_purpose IS NOT NULL
        OR email_ownership_request_tv IS NOT NULL
      )
    ) OR (
      email_ownership_verified_at IS NOT NULL
      AND (
        email_verification_token IS NOT NULL
        OR email_verification_sent_at IS NOT NULL
        OR email_verification_purpose IS NOT NULL
        OR email_ownership_request_tv IS NOT NULL
      )
    ) OR (
      email_verified_at IS NULL
      AND email_verification_purpose = 'email_ownership'
    )) AS completed_verification_leftover_tokens;

-- 14. Account verification, email ownership & effective policy breakdown (v1.5 + v1.6, design 7.14 / 7.15) [INFORMATIONAL ONLY: not an alert]
SELECT
  COUNT(*) AS total_users,
  COUNT(*) FILTER (WHERE email_verified_at IS NULL) AS unverified_accounts,
  COUNT(*) FILTER (WHERE email_verified_at IS NOT NULL AND account_verification_method IS NULL) AS verified_legacy_unknown_method,
  COUNT(*) FILTER (WHERE account_verification_method = 'admin_manual') AS verified_admin_manual,
  COUNT(*) FILTER (WHERE account_verification_method = 'email_link') AS verified_email_link,
  COUNT(*) FILTER (WHERE account_verification_method = 'google_oauth') AS verified_google_oauth,
  COUNT(*) FILTER (WHERE email_verified_at IS NOT NULL AND email_ownership_verified_at IS NULL) AS verified_without_ownership_proof,
  policy.require_email_ownership_for_password_reset,
  policy.require_email_ownership_for_event_emails
FROM users
CROSS JOIN (
  SELECT
    COALESCE(
      (SELECT require_email_ownership_for_password_reset FROM email_ownership_policies WHERE id = 1),
      true
    ) AS require_email_ownership_for_password_reset,
    COALESCE(
      (SELECT require_email_ownership_for_event_emails FROM email_ownership_policies WHERE id = 1),
      true
    ) AS require_email_ownership_for_event_emails
) AS policy
GROUP BY
  policy.require_email_ownership_for_password_reset,
  policy.require_email_ownership_for_event_emails;

-- 15. v1.6 email ownership policy & audit integrity invariants (design 6.16, 19.7) [Target: 0 across all counts]
SELECT
  (SELECT COUNT(*) FROM email_ownership_policies WHERE id <> 1) AS policy_non_singleton_rows,
  (SELECT COUNT(*) FROM email_ownership_policy_audits WHERE old_value = new_value) AS policy_noop_audit_rows;

-- 16. Curated registration Phase 2 contraction (m20261122_141653) [Target: 0 across both counts]
--  The waiting list, speaker fallback, extra-slot and capacity-audit objects are dropped for good.
--  a) legacy_tables_present: any of the four dropped tables still exists.
--  b) legacy_columns_present: any dropped events / event_participations / attendee_applications
--     column (two-ledger counters, cancellation_deadline, capacity_source, source/waitlist/promotion/
--     approval-priority columns) still exists. Non-zero on a database restored from a pre-Phase-2
--     backup until the forward migration has run.
SELECT
  (SELECT COUNT(*) FROM information_schema.tables
    WHERE table_schema = 'public'
      AND table_name IN ('speaker_submission_fallbacks', 'event_extra_slot_allocations',
                         'attendee_approval_priority_audits', 'event_capacity_audits')) AS legacy_tables_present,
  (SELECT COUNT(*) FROM information_schema.columns
    WHERE table_schema = 'public'
      AND ((table_name = 'events' AND column_name IN (
              'general_registered_count', 'extra_registered_count', 'allocated_extra_count',
              'cancellation_deadline'))
        OR (table_name = 'event_participations' AND column_name = 'capacity_source')
        OR (table_name = 'attendee_applications' AND column_name IN (
              'source_type', 'source_speaker_submission_id', 'waitlisted_at', 'promoted_at',
              'promoted_by', 'promotion_override_reason', 'promotion_mode',
              'original_waitlist_position', 'approval_priority_overridden',
              'approval_override_reason', 'approval_skipped_head_participation_id',
              'approval_priority_rank_at_decision')))) AS legacy_columns_present;

-- 17. Wave 1 lifecycle, agenda/slide-sharing, 24h reminder & post-event feedback invariants (v1.9, design 19.3.9) [Target: 0 across all counts]
SELECT
  (SELECT COUNT(*)
     FROM events e
    WHERE e.status = 'cancelled'
      AND e.cancelled_at > now() - interval '30 days'
      AND e.cancelled_at >= COALESCE(
        (SELECT to_timestamp(applied_at) FROM seaql_migrations
          WHERE version = 'm20261801_000001_speaker_and_event_lifecycle_notifications'),
        '-infinity'::timestamptz
      )
      AND NOT EXISTS (
        SELECT 1 FROM outbox_events o
         WHERE o.dedupe_key = 'event.cancelled:' || e.id::text
      )) AS cancelled_without_outbox,
  (SELECT COUNT(*)
     FROM speaker_submissions s
     JOIN event_participations p ON p.id = s.participation_id
     JOIN events e ON e.id = p.event_id
    WHERE p.participation_type = 'speaker'
      AND p.status = 'approved'
      AND s.session_starts_at IS NOT NULL
      AND (s.session_starts_at < e.starts_at OR s.session_ends_at > e.ends_at)) AS out_of_bounds_approved_sessions,
  (SELECT COUNT(*)
     FROM speaker_submissions s
    WHERE s.admin_share_slides_approved = true
      AND NOT EXISTS (
        SELECT 1 FROM speaker_submission_files f
         WHERE f.submission_id = s.id AND f.status = 'active'
      )) AS approved_slide_share_without_active_file,
  (SELECT COUNT(*)
     FROM events e
    WHERE e.status = 'published'
      AND e.starts_at > now() + interval '1 hour'
      AND e.starts_at <= now() + interval '23 hours'
      AND NOT EXISTS (
        SELECT 1 FROM outbox_events o
         WHERE o.dedupe_key = 'event.reminder_24h:' || e.id::text
      )) AS missing_reminder_24h_outbox,
  (SELECT COUNT(*)
     FROM event_feedbacks ef
     LEFT JOIN event_participations ep ON ep.id = ef.participation_id
    WHERE ep.id IS NULL
       OR ep.event_id <> ef.event_id
       OR ep.user_id <> ef.user_id
       OR ep.participation_type <> 'attendee'
       OR ep.status <> 'registered') AS invalid_event_feedback_rows,
  (SELECT COUNT(*)
     FROM speaker_session_feedbacks sf
     JOIN speaker_submissions s ON s.id = sf.submission_id
     JOIN event_participations sp ON sp.id = s.participation_id
     LEFT JOIN event_participations ap ON ap.id = sf.attendee_participation_id
    WHERE sp.event_id <> sf.event_id
       OR sp.participation_type <> 'speaker'
       OR sp.status <> 'approved'
       OR sp.user_id = sf.user_id
       OR ap.id IS NULL
       OR ap.event_id <> sf.event_id
       OR ap.user_id <> sf.user_id
       OR ap.participation_type <> 'attendee'
       OR ap.status <> 'registered') AS invalid_or_self_rated_session_feedback_rows;

-- 18. Curated registration ticket gating [Target: 0]
--  A ticket must only exist for a confirmed (registered) attendee row, never for a pending one.
SELECT
  (SELECT COUNT(*)
     FROM event_tickets et
     JOIN event_participations ep ON ep.id = et.participation_id
    WHERE ep.status = 'pending') AS premature_tickets_on_unconfirmed_rows;
