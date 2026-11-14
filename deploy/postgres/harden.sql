-- Run after every migration as app_owner (compose service `db-grants`; deploy/release.sh).
-- Idempotent. Default privileges (roles.sql) already cover new tables; this removes what the app
-- must never do (design 11.15, optional hardening). The app deletes only events (drafts),
-- outbox_events and email_notifications (purge); see src/services/events.rs and
-- src/tasks/purge_history.rs.
\set ON_ERROR_STOP on
REVOKE DELETE ON users, speaker_applications, event_registrations FROM app_runtime;
-- Migration bookkeeping is read-only for the runtime role.
REVOKE INSERT, UPDATE, DELETE ON seaql_migrations FROM app_runtime;
