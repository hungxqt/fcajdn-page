-- Run after every migration as app_owner (compose service `db-grants`; deploy/release.sh).
-- Idempotent. Default privileges (roles.sql) already cover new tables; this removes what the app
-- must never do (design 11.15, optional hardening). The app deletes only events (via
-- f_hard_delete_event), outbox_events, email_notifications, user_notifications, and
-- http_rate_limits (purge); see src/services/events/lifecycle.rs and src/tasks/purge_history.rs.
\set ON_ERROR_STOP on
REVOKE DELETE ON users, speaker_applications, event_participations, attendee_applications, speaker_submissions, speaker_submission_files FROM app_runtime;
-- v1.5: account_verification_audits is append-only; user_avatars are soft-retired for async purge (design 6.15, 11.19).
REVOKE UPDATE, DELETE ON account_verification_audits FROM app_runtime;
REVOKE DELETE ON user_avatars FROM app_runtime;
REVOKE DELETE ON event_banners FROM app_runtime;
-- Post-v1.7 / Wave 2 (V53 / Q51): unified admin audit log is strictly append-only.
REVOKE UPDATE, DELETE ON admin_audit_logs FROM app_runtime;
-- v1.6: the email ownership policy singleton is never deleted (a missing row means ON/ON);
-- its audit trail is append-only.
REVOKE DELETE ON email_ownership_policies FROM app_runtime;
REVOKE UPDATE, DELETE ON email_ownership_policy_audits FROM app_runtime;
-- v1.7: speaker fallback intents are closed in place (cancelled/activated/unavailable), never deleted (design 6.6.1).
REVOKE DELETE ON speaker_submission_fallbacks FROM app_runtime;
-- v1.9: post-event feedback & speaker session ratings are updated in place within the open window, never deleted (design 6.19, 11.23).
REVOKE DELETE ON event_feedbacks, speaker_session_feedbacks FROM app_runtime;
-- v1.10: capacity & approval-priority override audit trails are append-only;
-- targeted extra-slot allocations transition state in place and are never physically deleted (design 6.20.5).
GRANT SELECT, INSERT ON event_capacity_audits, attendee_approval_priority_audits TO app_runtime;
REVOKE UPDATE, DELETE ON event_capacity_audits, attendee_approval_priority_audits FROM app_runtime;

-- Finding 15: organizer event announcements are append-only; outbox purge detaches via ON DELETE SET NULL.
GRANT SELECT, INSERT ON event_announcements TO app_runtime;
GRANT USAGE, SELECT ON SEQUENCE event_announcements_id_seq TO app_runtime;
REVOKE UPDATE, DELETE ON event_announcements FROM app_runtime;
GRANT SELECT, INSERT, UPDATE ON event_extra_slot_allocations TO app_runtime;
REVOKE DELETE ON event_extra_slot_allocations FROM app_runtime;
GRANT USAGE, SELECT ON SEQUENCE event_capacity_audits_id_seq, attendee_approval_priority_audits_id_seq, event_extra_slot_allocations_id_seq TO app_runtime;
-- Wave 3 Finding 19: TOTP credentials transition in place (pending -> active -> disabled) and
-- recovery codes close in place via used_at / revoked_at; the runtime never deletes either.
REVOKE DELETE ON user_totp_credentials, user_recovery_codes FROM app_runtime;
-- v1.3 M3+: legacy v1.2 speaker tables are frozen read-only for the runtime role (design 19.2.2, 19.3.4).
REVOKE INSERT, UPDATE, DELETE ON speaker_applications, speaker_profiles FROM app_runtime;
-- Migration bookkeeping is read-only for the runtime role.
REVOKE INSERT, UPDATE, DELETE ON seaql_migrations FROM app_runtime;
-- Wave 3 (ADR-009): shared multi-replica SMTP token bucket singleton is updated in place, never deleted.
REVOKE DELETE ON smtp_rate_limits FROM app_runtime;

-- Wave 4 (Finding 26): issued admission tickets and door check-in receipts are strictly append-only.
GRANT SELECT, INSERT ON event_tickets, event_check_ins TO app_runtime;
REVOKE UPDATE, DELETE ON event_tickets, event_check_ins FROM app_runtime;
GRANT USAGE, SELECT ON SEQUENCE event_tickets_id_seq, event_check_ins_id_seq TO app_runtime;

-- Wave 4 (Finding 26): logical backup heartbeats are written exclusively by deploy/backup.sh and
-- deploy/release.sh as app_owner; app_runtime holds SELECT only and cannot forge or delete runs.
GRANT SELECT ON backup_runs TO app_runtime;
REVOKE INSERT, UPDATE, DELETE ON backup_runs FROM app_runtime;
REVOKE USAGE, SELECT, UPDATE ON SEQUENCE backup_runs_id_seq FROM app_runtime;

-- Wave 4 (Finding 23): scoped event staff assignments are revoked in place, never physically deleted.
GRANT SELECT, INSERT, UPDATE ON event_staff_assignments TO app_runtime;
REVOKE DELETE ON event_staff_assignments FROM app_runtime;
GRANT USAGE, SELECT ON SEQUENCE event_staff_assignments_id_seq TO app_runtime;

-- Wave 4 (Finding 24): email_suppressions are lifted in place (never deleted); email_delivery_events is append-only.
GRANT SELECT, INSERT, UPDATE ON email_suppressions TO app_runtime;
REVOKE DELETE ON email_suppressions FROM app_runtime;
GRANT SELECT, INSERT ON email_delivery_events TO app_runtime;
REVOKE UPDATE, DELETE ON email_delivery_events FROM app_runtime;
GRANT USAGE, SELECT ON SEQUENCE email_suppressions_id_seq, email_delivery_events_id_seq TO app_runtime;

-- Wave 4 (Finding 25): user_notifications is an ephemeral inbox purged in batches by purge_history.
GRANT SELECT, INSERT, UPDATE, DELETE ON user_notifications TO app_runtime;
GRANT USAGE, SELECT ON SEQUENCE user_notifications_id_seq TO app_runtime;

-- Wave 4 (Finding 27): issued certificates are append-only verifiable credentials.
GRANT SELECT, INSERT ON event_certificates TO app_runtime;
REVOKE UPDATE, DELETE ON event_certificates FROM app_runtime;
GRANT USAGE, SELECT ON SEQUENCE event_certificates_id_seq TO app_runtime;

-- Wave 4 (Finding 28): http_rate_limits is an UNLOGGED token-bucket table purged in batches by purge_history.
GRANT SELECT, INSERT, UPDATE, DELETE ON http_rate_limits TO app_runtime;

-- Wave 4 (Finding 29): intake questions are archived in place, never deleted; submitted answers are append-only.
GRANT SELECT, INSERT, UPDATE ON event_intake_questions TO app_runtime;
REVOKE DELETE ON event_intake_questions FROM app_runtime;
GRANT SELECT, INSERT ON attendee_application_answers TO app_runtime;
REVOKE UPDATE, DELETE ON attendee_application_answers FROM app_runtime;
GRANT USAGE, SELECT ON SEQUENCE event_intake_questions_id_seq, attendee_application_answers_id_seq TO app_runtime;

-- Vietnamese search folding function
GRANT EXECUTE ON FUNCTION public.f_vn_fold(text) TO app_runtime;

-- Controlled single-event hard removal function (runs as app_owner while keeping direct child DELETE revoked).
REVOKE ALL ON FUNCTION public.f_hard_delete_event(bigint) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION public.f_hard_delete_event(bigint) TO app_runtime;

-- Backup & monitoring read access to existing loco_queue objects for app_owner (review-a m11).
-- A no-op when db-grants runs as app_owner (the compose `db-grants` service and restore.sh both do):
-- on a fresh database the roles.sql default privileges already cover it, and restore.sh grants
-- explicitly as superuser. The block only acts when run as superuser or app_queue (manual fixes).
-- Databases initialised before review-a m11: see the one-time upgrade in docs/runbooks/db-restore.md.
DO $$
BEGIN
  IF EXISTS (SELECT 1 FROM information_schema.schemata WHERE schema_name = 'loco_queue')
     AND (
       EXISTS (SELECT 1 FROM pg_roles WHERE rolname = current_user AND rolsuper)
       OR EXISTS (
         SELECT 1 FROM information_schema.schemata
          WHERE schema_name = 'loco_queue' AND schema_owner = current_user
       )
     ) THEN
    EXECUTE 'GRANT USAGE ON SCHEMA loco_queue TO app_owner';
    EXECUTE 'GRANT SELECT ON ALL TABLES IN SCHEMA loco_queue TO app_owner';
    EXECUTE 'GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA loco_queue TO app_owner';
  END IF;
END
$$;
