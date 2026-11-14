-- Run after every migration as app_owner (compose service `db-grants`; deploy/release.sh).
-- Idempotent. Default privileges (roles.sql) already cover new tables; this removes what the app
-- must never do (design 11.15, optional hardening). The app deletes only events (drafts),
-- outbox_events and email_notifications (purge); see src/services/events.rs and
-- src/tasks/purge_history.rs.
\set ON_ERROR_STOP on
REVOKE DELETE ON users, speaker_applications, event_registrations FROM app_runtime;
-- Migration bookkeeping is read-only for the runtime role.
REVOKE INSERT, UPDATE, DELETE ON seaql_migrations FROM app_runtime;

-- Backup & monitoring read access to existing loco_queue objects for app_owner (review-a m11).
-- Safe when db-grants runs as app_owner on a fresh DB (roles.sql default privileges cover it);
-- applies retroactively when run as superuser or app_queue (e.g. during restore.sh or manual fixes).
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
