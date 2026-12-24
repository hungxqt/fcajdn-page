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
-- Multi-account Switch: the account sign-in security log is append-only. DELETE stays for the
-- retention purge (auth_session.account_audit_retention_days). Guarded so the script also runs
-- on databases migrated only part of the way (migration tests).
DO $$
BEGIN
  IF to_regclass('account_session_audit_logs') IS NOT NULL THEN
    EXECUTE 'REVOKE UPDATE ON account_session_audit_logs FROM app_runtime';
  END IF;
END
$$;
-- v1.6: the email ownership policy singleton is never deleted (a missing row means ON/ON);
-- its audit trail is append-only.
REVOKE DELETE ON email_ownership_policies FROM app_runtime;
REVOKE UPDATE, DELETE ON email_ownership_policy_audits FROM app_runtime;
-- v1.9: post-event feedback & speaker session ratings are updated in place within the open window, never deleted (design 6.19, 11.23).
REVOKE DELETE ON event_feedbacks, speaker_session_feedbacks FROM app_runtime;
-- Curated registration Phase 2 (m20261122_141653) dropped speaker_submission_fallbacks,
-- event_capacity_audits, attendee_approval_priority_audits and event_extra_slot_allocations;
-- nothing to restrict on them any more (a REVOKE on a missing table would fail this script).

-- Finding 15: organizer event announcements are append-only; outbox purge detaches via ON DELETE SET NULL.
GRANT SELECT, INSERT ON event_announcements TO app_runtime;
GRANT USAGE, SELECT ON SEQUENCE event_announcements_id_seq TO app_runtime;
REVOKE UPDATE, DELETE ON event_announcements FROM app_runtime;
-- Wave 3 Finding 19: TOTP credentials transition in place (pending -> active -> disabled) and
-- recovery codes close in place via used_at / revoked_at; the runtime never deletes either.
REVOKE DELETE ON user_totp_credentials, user_recovery_codes FROM app_runtime;
-- v1.3 M3+: legacy v1.2 speaker tables are frozen read-only for the runtime role (design 19.2.2, 19.3.4).
REVOKE INSERT, UPDATE, DELETE ON speaker_applications, speaker_profiles FROM app_runtime;
-- Migration bookkeeping is read-only for the runtime role.
REVOKE INSERT, UPDATE, DELETE ON seaql_migrations FROM app_runtime;
-- Wave 3 (ADR-009): shared multi-replica SMTP token bucket singleton is updated in place, never deleted.
REVOKE DELETE ON smtp_rate_limits FROM app_runtime;

-- Wave 4 (Finding 26): issued admission tickets and door check-in receipts are strictly append-only,
-- except narrow ticket invalidation metadata updated once when an approved participation is rejected/revoked.
GRANT SELECT, INSERT ON event_tickets, event_check_ins TO app_runtime;
REVOKE UPDATE, DELETE ON event_tickets, event_check_ins FROM app_runtime;
GRANT UPDATE (status, invalidated_at, invalidated_by, invalidation_reason, updated_at) ON event_tickets TO app_runtime;
GRANT USAGE, SELECT ON SEQUENCE event_tickets_id_seq, event_check_ins_id_seq TO app_runtime;

GRANT SELECT, INSERT, UPDATE ON event_participation_restrictions TO app_runtime;
REVOKE DELETE ON event_participation_restrictions FROM app_runtime;
GRANT USAGE, SELECT ON SEQUENCE event_participation_restrictions_id_seq TO app_runtime;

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

-- Wave 5: event series, co-speakers, live Q&A, passkeys, calendar feeds, topics, badges, reactions, venue maps, presence, recaps, UI hints.
GRANT SELECT, INSERT, UPDATE ON event_series TO app_runtime;
REVOKE DELETE ON event_series FROM app_runtime;
GRANT USAGE, SELECT ON SEQUENCE event_series_id_seq TO app_runtime;

GRANT SELECT, INSERT, UPDATE ON speaker_submission_co_speakers TO app_runtime;
REVOKE DELETE ON speaker_submission_co_speakers FROM app_runtime;
GRANT USAGE, SELECT ON SEQUENCE speaker_submission_co_speakers_id_seq TO app_runtime;

GRANT SELECT, INSERT, UPDATE ON event_questions TO app_runtime;
REVOKE DELETE ON event_questions FROM app_runtime;
GRANT USAGE, SELECT ON SEQUENCE event_questions_id_seq TO app_runtime;

GRANT SELECT, INSERT, DELETE ON event_question_upvotes TO app_runtime;

GRANT SELECT, INSERT, UPDATE ON user_passkeys TO app_runtime;
REVOKE DELETE ON user_passkeys FROM app_runtime;
GRANT USAGE, SELECT ON SEQUENCE user_passkeys_id_seq TO app_runtime;

GRANT SELECT, INSERT, UPDATE, DELETE ON webauthn_challenges TO app_runtime;
GRANT USAGE, SELECT ON SEQUENCE webauthn_challenges_id_seq TO app_runtime;

GRANT SELECT, INSERT, UPDATE ON user_calendar_feeds TO app_runtime;
REVOKE DELETE ON user_calendar_feeds FROM app_runtime;
GRANT USAGE, SELECT ON SEQUENCE user_calendar_feeds_id_seq TO app_runtime;

GRANT SELECT, INSERT, UPDATE ON community_topic_requests TO app_runtime;
REVOKE DELETE ON community_topic_requests FROM app_runtime;
GRANT USAGE, SELECT ON SEQUENCE community_topic_requests_id_seq TO app_runtime;

GRANT SELECT, INSERT, DELETE ON community_topic_votes TO app_runtime;
GRANT SELECT, INSERT, UPDATE, DELETE ON community_topic_speaker_interests TO app_runtime;

GRANT SELECT ON badges TO app_runtime;
REVOKE INSERT, UPDATE, DELETE ON badges FROM app_runtime;
GRANT SELECT, INSERT, UPDATE ON user_badges TO app_runtime;
REVOKE DELETE ON user_badges FROM app_runtime;
GRANT USAGE, SELECT ON SEQUENCE user_badges_id_seq TO app_runtime;

GRANT SELECT, INSERT ON event_reactions TO app_runtime;
REVOKE UPDATE, DELETE ON event_reactions FROM app_runtime;
GRANT USAGE, SELECT ON SEQUENCE event_reactions_id_seq TO app_runtime;

GRANT SELECT, INSERT, UPDATE ON event_venue_maps TO app_runtime;
REVOKE DELETE ON event_venue_maps FROM app_runtime;
GRANT USAGE, SELECT ON SEQUENCE event_venue_maps_id_seq TO app_runtime;

GRANT SELECT, INSERT, UPDATE, DELETE ON event_presence TO app_runtime;

GRANT SELECT, INSERT, UPDATE ON user_event_recaps TO app_runtime;
REVOKE DELETE ON user_event_recaps FROM app_runtime;
GRANT USAGE, SELECT ON SEQUENCE user_event_recaps_id_seq TO app_runtime;

GRANT SELECT, INSERT, DELETE ON user_ui_hint_dismissals TO app_runtime;

GRANT SELECT, INSERT, UPDATE ON user_oauth_identities TO app_runtime;
REVOKE DELETE ON user_oauth_identities FROM app_runtime;
GRANT USAGE, SELECT ON SEQUENCE user_oauth_identities_id_seq TO app_runtime;

GRANT SELECT, INSERT, UPDATE, DELETE ON oauth_transactions TO app_runtime;
GRANT USAGE, SELECT ON SEQUENCE oauth_transactions_id_seq TO app_runtime;

GRANT SELECT, INSERT, UPDATE, DELETE ON user_step_up_proofs TO app_runtime;
GRANT USAGE, SELECT ON SEQUENCE user_step_up_proofs_id_seq TO app_runtime;

GRANT SELECT, INSERT, UPDATE ON event_photo_albums, event_photos, event_photo_takedown_requests TO app_runtime;
REVOKE DELETE ON event_photo_albums, event_photos, event_photo_takedown_requests FROM app_runtime;
GRANT USAGE, SELECT ON SEQUENCE
  event_photo_albums_id_seq,
  event_photos_id_seq,
  event_photo_takedown_requests_id_seq
TO app_runtime;

GRANT SELECT, INSERT, UPDATE ON event_lucky_draw_prizes, event_lucky_draw_winners TO app_runtime;
REVOKE DELETE ON event_lucky_draw_prizes, event_lucky_draw_winners FROM app_runtime;
GRANT USAGE, SELECT ON SEQUENCE event_lucky_draw_prizes_id_seq TO app_runtime;
GRANT USAGE, SELECT ON SEQUENCE event_lucky_draw_winners_id_seq TO app_runtime;

GRANT SELECT, INSERT, UPDATE ON lab_checklist_templates TO app_runtime;
REVOKE DELETE ON lab_checklist_templates FROM app_runtime;
GRANT USAGE, SELECT ON SEQUENCE lab_checklist_templates_id_seq TO app_runtime;

GRANT SELECT, INSERT, UPDATE, DELETE ON lab_checklist_template_items TO app_runtime;
GRANT USAGE, SELECT ON SEQUENCE lab_checklist_template_items_id_seq TO app_runtime;

GRANT SELECT, INSERT, UPDATE ON event_lab_checklist_items TO app_runtime;
REVOKE DELETE ON event_lab_checklist_items FROM app_runtime;
GRANT USAGE, SELECT ON SEQUENCE event_lab_checklist_items_id_seq TO app_runtime;

GRANT SELECT, INSERT, DELETE ON event_lab_checklist_progress TO app_runtime;

-- Phase 2 (P2-F02): event directory opt-ins toggle in place (`opted_in = false`), never deleted by runtime.
GRANT SELECT, INSERT, UPDATE ON event_directory_opt_ins TO app_runtime;
REVOKE DELETE ON event_directory_opt_ins FROM app_runtime;
GRANT USAGE, SELECT ON SEQUENCE event_directory_opt_ins_id_seq TO app_runtime;

-- Live Polls & Mini-Quizzes: archive polls and lock submissions (selections replaceable via allow_vote_change; draft options editable).
GRANT SELECT, INSERT, UPDATE ON event_polls, event_poll_vote_submissions TO app_runtime;
REVOKE DELETE ON event_polls, event_poll_vote_submissions FROM app_runtime;
GRANT SELECT, INSERT, UPDATE, DELETE ON event_poll_options, event_poll_vote_selections TO app_runtime;
GRANT USAGE, SELECT ON SEQUENCE event_polls_id_seq TO app_runtime;
GRANT USAGE, SELECT ON SEQUENCE event_poll_options_id_seq TO app_runtime;
GRANT USAGE, SELECT ON SEQUENCE event_poll_vote_submissions_id_seq TO app_runtime;

GRANT SELECT, INSERT, UPDATE ON referral_codes TO app_runtime;
REVOKE DELETE ON referral_codes FROM app_runtime;
GRANT SELECT, INSERT ON event_attributions TO app_runtime;
REVOKE UPDATE, DELETE ON event_attributions FROM app_runtime;
GRANT USAGE, SELECT ON SEQUENCE referral_codes_id_seq TO app_runtime;
GRANT USAGE, SELECT ON SEQUENCE event_attributions_id_seq TO app_runtime;
GRANT SELECT, INSERT, UPDATE ON event_kiosk_configs TO app_runtime;
REVOKE DELETE ON event_kiosk_configs FROM app_runtime;
GRANT USAGE, SELECT ON SEQUENCE event_kiosk_configs_id_seq TO app_runtime;

-- Event Prep Checklist (P3-F04): templates are soft-archived only (`REVOKE DELETE`),
-- while template items and per-event prep tasks support organizer editing and cleanup.
GRANT SELECT, INSERT, UPDATE ON event_prep_templates TO app_runtime;
REVOKE DELETE ON event_prep_templates FROM app_runtime;
GRANT SELECT, INSERT, UPDATE, DELETE ON event_prep_template_items TO app_runtime;
GRANT SELECT, INSERT, UPDATE, DELETE ON event_prep_tasks TO app_runtime;
GRANT USAGE, SELECT ON SEQUENCE event_prep_templates_id_seq TO app_runtime;
GRANT USAGE, SELECT ON SEQUENCE event_prep_template_items_id_seq TO app_runtime;
GRANT USAGE, SELECT ON SEQUENCE event_prep_tasks_id_seq TO app_runtime;

-- Phase 3 (P3-F01): Sponsors & partners catalog (soft-archived in place; runtime DELETE revoked),
-- two-phase sponsor_logos (retired + S3 purged, runtime DELETE revoked), and mutable event_sponsors attachments.
GRANT SELECT, INSERT, UPDATE ON sponsors, sponsor_logos TO app_runtime;
REVOKE DELETE ON sponsors, sponsor_logos FROM app_runtime;
GRANT SELECT, INSERT, UPDATE, DELETE ON event_sponsors TO app_runtime;
GRANT USAGE, SELECT ON SEQUENCE sponsors_id_seq, sponsor_logos_id_seq, event_sponsors_id_seq TO app_runtime;

-- P3-F03: Organizer ChatOps webhooks (chatops_endpoints, chatops_deliveries)
GRANT SELECT, INSERT, UPDATE, DELETE ON chatops_endpoints TO app_runtime;
GRANT SELECT, INSERT, UPDATE, DELETE ON chatops_deliveries TO app_runtime;
GRANT USAGE, SELECT ON SEQUENCE chatops_endpoints_id_seq, chatops_deliveries_id_seq TO app_runtime;

-- P4-F04: Event volunteer management (event_volunteer_roles, event_volunteer_assignments)
REVOKE ALL ON event_volunteer_roles, event_volunteer_assignments FROM PUBLIC;
REVOKE DELETE, TRUNCATE ON event_volunteer_roles, event_volunteer_assignments FROM app_runtime;
GRANT SELECT, INSERT, UPDATE ON event_volunteer_roles, event_volunteer_assignments TO app_runtime;
GRANT USAGE, SELECT ON SEQUENCE event_volunteer_roles_id_seq, event_volunteer_assignments_id_seq TO app_runtime;

-- P4-F02: Community Resource Library (archived/preserved in place; runtime DELETE revoked)
GRANT SELECT, INSERT, UPDATE ON community_resources, community_resource_reports, resource_access_counters TO app_runtime;
REVOKE DELETE ON community_resources, community_resource_reports, resource_access_counters FROM app_runtime;
GRANT USAGE, SELECT ON SEQUENCE community_resources_id_seq, community_resource_reports_id_seq TO app_runtime;

-- System-wide Realtime Feature Flags: seeded via migration/runtime upsert, never deleted in runtime.
DO $$
BEGIN
  IF to_regclass('system_feature_flags') IS NOT NULL THEN
    EXECUTE 'GRANT SELECT, INSERT, UPDATE ON system_feature_flags TO app_runtime';
    EXECUTE 'REVOKE DELETE ON system_feature_flags FROM app_runtime';
    EXECUTE 'GRANT USAGE, SELECT ON SEQUENCE system_feature_flags_id_seq TO app_runtime';
  END IF;
END
$$;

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

-- Community contribution ledger (ADR-057): the ledger, rules and operations are insert-only; the
-- ledger state row is only updated; the repair queue is a work queue; evidence, opt-in and
-- capability rows change only in their listed columns. Guarded so the script also runs on a
-- database that predates the migration.
DO $$
BEGIN
  IF to_regclass('contribution_entries') IS NOT NULL THEN
    EXECUTE 'REVOKE ALL ON contribution_rules, contribution_ledger_state, contribution_operations, contribution_backfill_runs, contribution_reconcile_queue, contribution_entries, contribution_evidence, member_leaderboard_settings, admin_capability_grants FROM PUBLIC';
    EXECUTE 'GRANT SELECT, INSERT ON contribution_rules, contribution_operations, contribution_entries TO app_runtime';
    EXECUTE 'REVOKE UPDATE, DELETE ON contribution_rules, contribution_operations FROM app_runtime';
    EXECUTE 'REVOKE UPDATE, DELETE, TRUNCATE ON contribution_entries FROM app_runtime';
    EXECUTE 'GRANT SELECT, UPDATE ON contribution_ledger_state TO app_runtime';
    EXECUTE 'REVOKE INSERT, DELETE, TRUNCATE ON contribution_ledger_state FROM app_runtime';
    EXECUTE 'GRANT SELECT, INSERT, UPDATE ON contribution_backfill_runs TO app_runtime';
    EXECUTE 'REVOKE DELETE, TRUNCATE ON contribution_backfill_runs FROM app_runtime';
    EXECUTE 'GRANT SELECT, INSERT, DELETE ON contribution_reconcile_queue TO app_runtime';
    EXECUTE 'REVOKE UPDATE, TRUNCATE ON contribution_reconcile_queue FROM app_runtime';
    -- The repair drain claims markers `FOR UPDATE SKIP LOCKED`, and PostgreSQL requires UPDATE on
    -- at least one column for any row-locking clause. One harmless column is enough.
    EXECUTE 'GRANT UPDATE (error_code) ON contribution_reconcile_queue TO app_runtime';
    EXECUTE 'GRANT SELECT, INSERT ON contribution_evidence TO app_runtime';
    EXECUTE 'REVOKE UPDATE, DELETE, TRUNCATE ON contribution_evidence FROM app_runtime';
    EXECUTE 'GRANT UPDATE (operation_id, status, attached_at, expires_at) ON contribution_evidence TO app_runtime';
    EXECUTE 'GRANT SELECT, INSERT, UPDATE ON member_leaderboard_settings TO app_runtime';
    EXECUTE 'REVOKE DELETE, TRUNCATE ON member_leaderboard_settings FROM app_runtime';
    EXECUTE 'GRANT SELECT, INSERT ON admin_capability_grants TO app_runtime';
    EXECUTE 'REVOKE UPDATE, DELETE, TRUNCATE ON admin_capability_grants FROM app_runtime';
    EXECUTE 'GRANT UPDATE (revoked_at, revoked_via, revoke_reason) ON admin_capability_grants TO app_runtime';
    EXECUTE 'GRANT USAGE, SELECT ON SEQUENCE contribution_rules_id_seq, contribution_operations_id_seq, contribution_backfill_runs_id_seq, contribution_reconcile_queue_id_seq, contribution_entries_id_seq, contribution_evidence_id_seq, admin_capability_grants_id_seq TO app_runtime';
  END IF;
END
$$;