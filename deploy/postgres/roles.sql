-- Database roles (design 11.15, verification V7). Run ONCE as a superuser (the Postgres image does it
-- at first init through 10-roles.sh; on managed Postgres an operator runs it with
--   psql -v dbname=... -v owner_pw=... -v runtime_pw=... -v queue_pw=... -f roles.sql).
--
--   app_owner    owns the database and the `public` schema: runs migrations (DDL). Never used by the
--                running api/worker.
--   app_runtime  DATABASE_URL of api and worker: DML only, sequence usage. No DDL.
--   app_queue    QUEUE_URL: owns the Loco queue table `pg_loco_queue`. Loco creates and upgrades that
--                table at every boot (CREATE TABLE / ALTER TABLE ... ADD COLUMN IF NOT EXISTS), so the
--                role needs ownership. Its search_path points at its own schema `loco_queue`, so it holds
--                CREATE on that schema only and has no rights at all in `public`.
--
-- Nobody here is a superuser.
\set ON_ERROR_STOP on

CREATE ROLE app_owner   LOGIN PASSWORD :'owner_pw'   NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;
CREATE ROLE app_runtime LOGIN PASSWORD :'runtime_pw' NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;
CREATE ROLE app_queue   LOGIN PASSWORD :'queue_pw'   NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION;

ALTER DATABASE :"dbname" OWNER TO app_owner;
REVOKE ALL ON DATABASE :"dbname" FROM PUBLIC;
GRANT CONNECT ON DATABASE :"dbname" TO app_runtime, app_queue;

-- `public` belongs to pg_database_owner, i.e. app_owner. Nobody else may create objects there.
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
GRANT USAGE ON SCHEMA public TO app_runtime;

-- Tables and sequences created LATER by migrations (run as app_owner) get the runtime grants
-- automatically, so no grant step has to follow each migration.
ALTER DEFAULT PRIVILEGES FOR ROLE app_owner IN SCHEMA public
  GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO app_runtime;
ALTER DEFAULT PRIVILEGES FOR ROLE app_owner IN SCHEMA public
  GRANT USAGE, SELECT ON SEQUENCES TO app_runtime;

-- Queue schema. The role's own search_path makes `pg_loco_queue` land here.
CREATE SCHEMA loco_queue AUTHORIZATION app_queue;
ALTER ROLE app_queue IN DATABASE :"dbname" SET search_path = loco_queue;

-- Backup & monitoring access (design 10.10, 14.7, review-a m11): app_owner reads loco_queue for
-- pg_dump and operational queries; app_runtime remains isolated from loco_queue.
GRANT USAGE ON SCHEMA loco_queue TO app_owner;
ALTER DEFAULT PRIVILEGES FOR ROLE app_queue IN SCHEMA loco_queue
  GRANT SELECT ON TABLES TO app_owner;
ALTER DEFAULT PRIVILEGES FOR ROLE app_queue IN SCHEMA loco_queue
  GRANT USAGE, SELECT ON SEQUENCES TO app_owner;
ALTER ROLE app_owner IN DATABASE :"dbname" SET search_path = public, loco_queue;
