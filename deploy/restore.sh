#!/usr/bin/env bash
# Restore a custom-format pg_dump archive into a separate database, reapply hardening and
# per-DB search_path settings, verify design 19.3 invariants, and run the sweeps + ops_report.
#
#   deploy/restore.sh <dump-file> [--env-file deploy/.env.prod.local] [--target-db event_platform_restore] [--allow-overwrite-primary]
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

dump_file=""
env_file="deploy/.env.prod.local"
target_db="event_platform_restore"
allow_primary=0

while [ $# -gt 0 ]; do
  case "$1" in
    --env-file) env_file="$2"; shift 2 ;;
    --target-db) target_db="$2"; shift 2 ;;
    --allow-overwrite-primary) allow_primary=1; shift ;;
    -h|--help) sed -n '2,6p' "$0"; exit 0 ;;
    -*) echo "unknown option: $1" >&2; exit 2 ;;
    *)
      if [ -z "$dump_file" ]; then
        dump_file="$1"; shift
      else
        echo "unexpected argument: $1" >&2; exit 2
      fi
      ;;
  esac
done

[ -n "$dump_file" ] || { sed -n '2,6p' "$0" >&2; exit 2; }
[ -f "$dump_file" ] || { echo "dump file not found: $dump_file" >&2; exit 2; }
[ -f "$env_file" ] || { echo "env file not found: $env_file" >&2; exit 2; }

env_val() {
  sed -n "s/^$1=//p" "$env_file" | head -n1 | tr -d '\r'
}

pg_db="$(env_val POSTGRES_DB)"
pg_db="${pg_db:-event_platform}"
superuser="$(env_val POSTGRES_SUPERUSER)"
superuser="${superuser:-db_admin}"
pg_pw="$(env_val POSTGRES_PASSWORD)"
owner_pw="$(env_val APP_OWNER_PASSWORD)"
runtime_pw="$(env_val APP_RUNTIME_PASSWORD)"
queue_pw="$(env_val APP_QUEUE_PASSWORD)"
db_host="$(env_val DB_HOST)"
db_host="${db_host:-postgres}"
db_port="$(env_val DB_PORT)"
db_port="${db_port:-5432}"
sslmode="$(env_val DB_SSLMODE)"
sslmode="${sslmode:-require}"

[ -n "$pg_pw" ] && [ -n "$owner_pw" ] && [ -n "$runtime_pw" ] && [ -n "$queue_pw" ] || {
  echo "database passwords missing in $env_file" >&2; exit 2
}

if [ "$db_host" != "postgres" ]; then
  echo "refusing to run: DB_HOST='$db_host' is not the Compose 'postgres' service. This script drives" >&2
  echo "pg_restore/psql inside that container; for managed Postgres use provider snapshots/PITR" >&2
  echo "(docs/runbooks/db-restore.md section 1)." >&2
  exit 2
fi

if [ "$target_db" = "$pg_db" ] && [ "$allow_primary" != 1 ]; then
  echo "refusing to drop and recreate primary database '$pg_db' without --allow-overwrite-primary" >&2
  exit 2
fi

if [[ ! "$target_db" =~ ^[A-Za-z_][A-Za-z0-9_]*$ ]]; then
  echo "invalid target database identifier: $target_db" >&2
  exit 2
fi

compose() {
  docker compose -f deploy/docker-compose.prod.yml --env-file "$env_file" "$@"
}

if [ -z "${IMAGE_TAG:-}" ]; then
  running_img="$(compose ps --format '{{.Image}}' api 2>/dev/null | head -n1 || true)"
  if [ -n "$running_img" ] && [[ "$running_img" == *:* ]]; then
    export IMAGE_TAG="${running_img##*:}"
  fi
fi

psql_super() {
  local db="$1"
  shift
  PGPASSWORD="$pg_pw" PGSSLMODE="$sslmode" compose exec -T -e PGPASSWORD -e PGSSLMODE \
    postgres psql -v ON_ERROR_STOP=1 -U "$superuser" -d "$db" "$@"
}

psql_owner() {
  local db="$1"
  shift
  PGPASSWORD="$owner_pw" PGSSLMODE="$sslmode" compose exec -T -e PGPASSWORD -e PGSSLMODE \
    postgres psql -v ON_ERROR_STOP=1 -U app_owner -d "$db" "$@"
}

start_epoch="$(date +%s)"
echo "restore: verifying archive TOC of $dump_file"
toc="$(compose exec -T postgres pg_restore -l < "$dump_file")"
grep -q "TABLE public events" <<<"$toc" || { echo "restore FAILED: 'events' missing from dump TOC" >&2; exit 1; }

echo "restore: recreating target database '$target_db'"
psql_super postgres -v target_db="$target_db" <<'SQL'
SELECT pg_terminate_backend(pid)
FROM pg_stat_activity
WHERE datname = :'target_db' AND pid <> pg_backend_pid();
DROP DATABASE IF EXISTS :"target_db";
CREATE DATABASE :"target_db" OWNER app_owner;
REVOKE ALL ON DATABASE :"target_db" FROM PUBLIC;
GRANT CONNECT ON DATABASE :"target_db" TO app_owner, app_runtime, app_queue;
SQL

echo "restore: configuring schemas, default privileges, and per-DB search_path"
psql_super "$target_db" -v target_db="$target_db" <<'SQL'
REVOKE CREATE ON SCHEMA public FROM PUBLIC;
GRANT USAGE ON SCHEMA public TO app_runtime;
ALTER DEFAULT PRIVILEGES FOR ROLE app_owner IN SCHEMA public
  GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO app_runtime;
ALTER DEFAULT PRIVILEGES FOR ROLE app_owner IN SCHEMA public
  GRANT USAGE, SELECT ON SEQUENCES TO app_runtime;
ALTER ROLE app_queue IN DATABASE :"target_db" SET search_path = loco_queue;
ALTER ROLE app_owner IN DATABASE :"target_db" SET search_path = public, loco_queue;
SQL

echo "restore: restoring 'public' schema as app_owner"
PGPASSWORD="$owner_pw" PGSSLMODE="$sslmode" compose exec -T -e PGPASSWORD -e PGSSLMODE \
  postgres pg_restore --no-owner --no-acl --exit-on-error -n public -U app_owner -d "$target_db" < "$dump_file"

if grep -q "loco_queue" <<<"$toc"; then
  echo "restore: restoring 'loco_queue' schema as app_queue"
  psql_super "$target_db" -v target_db="$target_db" <<'SQL'
CREATE SCHEMA IF NOT EXISTS loco_queue AUTHORIZATION app_queue;
SQL
  PGPASSWORD="$queue_pw" PGSSLMODE="$sslmode" compose exec -T -e PGPASSWORD -e PGSSLMODE \
    postgres pg_restore --no-owner --no-acl --exit-on-error -n loco_queue -U app_queue -d "$target_db" < "$dump_file"
  psql_super "$target_db" -v target_db="$target_db" <<'SQL'
GRANT USAGE ON SCHEMA loco_queue TO app_owner;
GRANT SELECT ON ALL TABLES IN SCHEMA loco_queue TO app_owner;
GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA loco_queue TO app_owner;
ALTER DEFAULT PRIVILEGES FOR ROLE app_queue IN SCHEMA loco_queue
  GRANT SELECT ON TABLES TO app_owner;
ALTER DEFAULT PRIVILEGES FOR ROLE app_queue IN SCHEMA loco_queue
  GRANT USAGE, SELECT ON SEQUENCES TO app_owner;
SQL
else
  echo "restore: archive has no loco_queue entries; creating empty schema owned by app_queue"
  psql_super "$target_db" <<'SQL'
CREATE SCHEMA loco_queue AUTHORIZATION app_queue;
GRANT USAGE ON SCHEMA loco_queue TO app_owner;
ALTER DEFAULT PRIVILEGES FOR ROLE app_queue IN SCHEMA loco_queue
  GRANT SELECT ON TABLES TO app_owner;
ALTER DEFAULT PRIVILEGES FOR ROLE app_queue IN SCHEMA loco_queue
  GRANT USAGE, SELECT ON SEQUENCES TO app_owner;
SQL
fi

echo "restore: applying /opt/harden.sql"
MSYS_NO_PATHCONV=1 PGPASSWORD="$owner_pw" PGSSLMODE="$sslmode" compose exec -T -e PGPASSWORD -e PGSSLMODE \
  postgres psql -v ON_ERROR_STOP=1 -U app_owner -d "$target_db" -f /opt/harden.sql

restore_db_url="postgres://app_runtime:${runtime_pw}@${db_host}:${db_port}/${target_db}?sslmode=${sslmode}"
restore_queue_url="postgres://app_queue:${queue_pw}@${db_host}:${db_port}/${target_db}?sslmode=${sslmode}"

# Run a task against the restored database. The URLs carry passwords: pass them through the
# environment (-e NAME without a value), never on the docker command line.
run_task() {
  DATABASE_URL="$restore_db_url" QUEUE_URL="$restore_queue_url" \
    compose --profile tools run --rm --no-deps -e DATABASE_URL -e QUEUE_URL api task "$@"
}

# Design 12.5: sweeps first, before any report. No worker runs against the drill database (it
# would send real email), so leases that were in flight at dump time are not reclaimed here.
for t in outbox_sweep email_notification_sweep; do
  echo "restore: running task '$t' against '$target_db'"
  run_task "$t"
done

echo "restore: running section 19.3 + 19.3.6 reconciliation invariants against '$target_db'"
inv_output="$(psql_owner "$target_db" -t -A -F '|' <<'SQL'
SELECT
  (SELECT COUNT(*) FROM (
     SELECT e.id FROM events e
     LEFT JOIN event_participations r
       ON r.event_id = e.id AND r.participation_type = 'attendee'
     GROUP BY e.id
     HAVING e.registered_count <> COUNT(r.id) FILTER (WHERE r.status = 'registered')
   ) AS drift),
  (SELECT COUNT(*) FROM events e
    WHERE e.status IN ('published', 'cancelled', 'completed')
      AND e.published_at > now() - interval '30 days'
      AND NOT EXISTS (SELECT 1 FROM outbox_events o WHERE o.dedupe_key = 'event.published:' || e.id::text)),
  (SELECT COUNT(*) FROM (
     SELECT e.id FROM events e
     LEFT JOIN event_participations r
       ON r.event_id = e.id AND r.participation_type = 'speaker'
     GROUP BY e.id
     HAVING e.approved_speaker_count <> COUNT(r.id) FILTER (WHERE r.status = 'approved')
   ) AS speaker_drift),
  (SELECT
     (SELECT COUNT(*) FROM outbox_events WHERE status = 'processing' AND lease_expires_at < now() - interval '10 minutes')
     + (SELECT COUNT(*) FROM email_notifications WHERE status = 'sending' AND lease_expires_at < now() - interval '10 minutes')),
  (SELECT COUNT(*) FROM (
     SELECT event_id, user_id
       FROM event_participations
      WHERE status IN ('registered', 'pending', 'approved')
      GROUP BY event_id, user_id
     HAVING count(*) > 1
   ) AS dupes),
  (SELECT to_regclass('attendee_applications') IS NOT NULL);
SQL
)"
IFS='|' read -r drift missing_outbox speaker_count_drift expired_leases active_dupes has_attendee_apps <<<"$inv_output"

orphan_attendee=0
decision_mismatch=0
pending_missing_app=0
self_review=0
if [ "$has_attendee_apps" = "t" ]; then
  v14_inv_output="$(psql_owner "$target_db" -t -A -F '|' <<'SQL'
WITH cutover AS (
  SELECT COALESCE(
    (SELECT to_timestamp(applied_at)
       FROM seaql_migrations
      WHERE version = 'm20261401_000001_attendee_applications'),
    'infinity'::timestamptz
  ) AS ts
)
SELECT
  (SELECT COUNT(*) FROM event_participations p, cutover c
    WHERE p.participation_type = 'attendee'
      AND p.created_at >= c.ts
      AND NOT EXISTS (SELECT 1 FROM attendee_applications a WHERE a.participation_id = p.id)),
  (SELECT COUNT(*) FROM event_participations p
    JOIN attendee_applications a ON a.participation_id = p.id
    WHERE p.participation_type = 'attendee'
      AND ((p.status = 'registered' AND (a.reviewed_at IS NULL OR a.reviewed_by IS NULL))
        OR (p.status = 'rejected' AND (a.reviewed_at IS NULL OR a.reviewed_by IS NULL OR a.review_note IS NULL))
        OR (p.status = 'pending' AND (a.reviewed_at IS NOT NULL OR a.reviewed_by IS NOT NULL OR a.review_note IS NOT NULL)))),
  (SELECT COUNT(*) FROM event_participations p
    WHERE p.participation_type = 'attendee' AND p.status = 'pending'
      AND NOT EXISTS (SELECT 1 FROM attendee_applications a WHERE a.participation_id = p.id)),
  (SELECT COUNT(*) FROM attendee_applications a
    JOIN event_participations p ON p.id = a.participation_id
    WHERE a.reviewed_by = p.user_id);
SQL
)"
  IFS='|' read -r orphan_attendee decision_mismatch pending_missing_app self_review <<<"$v14_inv_output"
fi
echo "restore: 19.3+19.3.6 invariant counts (counter_drift|missing_outbox|speaker_count_drift|expired_leases|active_dupes|has_v14_apps|orphan_attendee|decision_mismatch|pending_missing_app|self_review) = ${drift:-x}|${missing_outbox:-x}|${speaker_count_drift:-x}|${expired_leases:-x}|${active_dupes:-x}|${has_attendee_apps:-x}|${orphan_attendee:-x}|${decision_mismatch:-x}|${pending_missing_app:-x}|${self_review:-x}"

# Hard gate: only the data-integrity invariants. A consistent pg_dump snapshot must satisfy them.
if [ "${drift:-x}" != "0" ] || [ "${missing_outbox:-x}" != "0" ] || [ "${speaker_count_drift:-x}" != "0" ] || [ "${active_dupes:-x}" != "0" ] || [ "${orphan_attendee:-x}" != "0" ] || [ "${decision_mismatch:-x}" != "0" ] || [ "${pending_missing_app:-x}" != "0" ] || [ "${self_review:-x}" != "0" ]; then
  echo "restore FAILED: section 19.3/19.3.6 data-integrity invariant violation ($inv_output | ${v14_inv_output:-skip_pre_v14})" >&2
  exit 1
fi
# Report only: leases that were in flight at dump time expire naturally once a worker runs
# against this data (design 12.5). Not a restore defect.
if [ "${expired_leases:-0}" != "0" ]; then
  echo "restore: NOTE ${expired_leases} outbox/email lease(s) were in flight when the dump was taken and are expired." >&2
  echo "restore: NOTE expected on restored data; a worker reclaims them after cutover (design 12.5)." >&2
fi

echo "restore: running task 'check_registration_counters' against '$target_db'"
run_task check_registration_counters

# Informational: a restored production snapshot may legitimately breach operational thresholds
# (stale queue, recent failures). The JSON is printed for the operator and is not a gate.
echo "restore: running task 'ops_report' (allow_degraded) against '$target_db'"
run_task ops_report allow_degraded:true

end_epoch="$(date +%s)"
echo "RESTORE DRILL PASSED: database '$target_db' verified in $((end_epoch - start_epoch))s (integrity invariants 0; expired_leases=${expired_leases:-0}, informational)"
