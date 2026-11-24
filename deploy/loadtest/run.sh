#!/usr/bin/env bash
# Run the WS-C k6 load benchmarks on a throwaway copy of the production stack, verifying the
# design 3.2 latencies, capacity serialisation (no oversell), publish fan-out, the 19.3
# invariants after load, and `ops_report`.
#
#   deploy/loadtest/run.sh [--env-file deploy/.env.prod.local] [--keep]
#
# Safety: the run uses its own Compose project (LOADTEST_PROJECT, must contain "loadtest", default
# `event-platform-loadtest`), so it gets its own containers and its own `pgdata` volume and never
# touches the real stack's database. It refuses to run unless MAILER_HOST=mailpit, because the
# fan-out step sends real email. The project is torn down with `down -v` at the end unless
# `--keep` is given. A real stack on the same host must be stopped first (ports 8443/8080).
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$root"

env_file="deploy/.env.prod.local"
keep=false
k6_image="${K6_IMAGE:-grafana/k6:0.54.0@sha256:1f40432b1cbe7234e977f96c362c9bc550a2d2b583d014dd8669fe40d3e9e755}"

while [ $# -gt 0 ]; do
  case "$1" in
    --env-file) env_file="$2"; shift 2 ;;
    --keep) keep=true; shift ;;
    -h|--help) sed -n '2,13p' "$0"; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

[ -f "$env_file" ] || { echo "env file not found: $env_file" >&2; exit 2; }

env_val() {
  sed -n "s/^$1=//p" "$env_file" | head -n1 | sed -E 's/[[:space:]]+#.*$//' | tr -d '\r'
}

mailer_host="$(env_val MAILER_HOST)"
if [ "$mailer_host" != "mailpit" ]; then
  echo "refusing: MAILER_HOST must be 'mailpit' for a load test (fan-out sends real email); got '${mailer_host:-<unset>}'" >&2
  exit 2
fi

# The shell environment overrides --env-file values in Compose, so pin the checked value.
export MAILER_HOST=mailpit

# A project name already exported for a real stack must never be reused here.
export COMPOSE_PROJECT_NAME="${LOADTEST_PROJECT:-event-platform-loadtest}"
case "$COMPOSE_PROJECT_NAME" in
  *loadtest*) ;;
  *) echo "refusing: LOADTEST_PROJECT must contain 'loadtest' (got '$COMPOSE_PROJECT_NAME')" >&2; exit 2 ;;
esac

sha="$(git rev-parse --short HEAD)"
export IMAGE_TAG="${IMAGE_TAG:-$sha}"
# Secrets travel as exported env vars and `-e NAME` pass-through, never as `-e NAME=value`
# arguments that would show up in process listings.
CSRF_SECRET="$(env_val CSRF_SECRET)"
ORIGIN="$(env_val FRONTEND_URL)"
ORIGIN="${ORIGIN:-https://127.0.0.1}"
PGPASSWORD="$(env_val APP_OWNER_PASSWORD)"
export CSRF_SECRET ORIGIN PGPASSWORD
pg_db="$(env_val POSTGRES_DB)"
pg_db="${pg_db:-event_platform}"
sslmode="$(env_val DB_SSLMODE)"
sslmode="${sslmode:-require}"

[ -n "$CSRF_SECRET" ] && [ -n "$PGPASSWORD" ] || {
  echo "CSRF_SECRET or APP_OWNER_PASSWORD missing in $env_file" >&2
  exit 2
}

compose() {
  docker compose --profile local -f deploy/docker-compose.prod.yml --env-file "$env_file" "$@"
}

# psql inside the postgres container, over the Compose network (`-h postgres`), so the
# password and TLS rules are really exercised instead of the loopback defaults.
psql_owner() {
  compose exec -T -e PGPASSWORD -e PGSSLMODE="$sslmode" postgres \
    psql -v ON_ERROR_STOP=1 -h postgres -U app_owner -d "$pg_db" "$@"
}

cleanup() {
  if [ "$keep" = true ]; then
    echo "==> --keep: restoring default proxy rate limits; project $COMPOSE_PROJECT_NAME left running"
    compose up -d --no-deps --wait --force-recreate proxy >/dev/null 2>&1 \
      || echo "WARNING: failed to restore proxy limits; recreate the proxy by hand" >&2
  else
    echo "==> Tearing down project $COMPOSE_PROJECT_NAME (down -v)"
    compose down -v >/dev/null 2>&1 \
      || echo "WARNING: teardown failed; run: COMPOSE_PROJECT_NAME=$COMPOSE_PROJECT_NAME docker compose --profile local -f deploy/docker-compose.prod.yml down -v" >&2
  fi
}

echo "==> 1/5 Deploy a fresh stack in project $COMPOSE_PROJECT_NAME and lift proxy limits for the run"
trap cleanup EXIT
deploy/release.sh --env-file "$env_file" --local --skip-smoke
PROXY_API_RATE=10000r/s PROXY_API_BURST=5000 compose up -d --no-deps --wait --force-recreate proxy

echo "==> 2/5 Seeding load-test users, events, and preferences as app_owner"
psql_owner < deploy/loadtest/seed.sql

proxy_cid="$(compose ps -q proxy)"
[ -n "$proxy_cid" ] || { echo "proxy container not found" >&2; exit 1; }

run_k6() {
  local script="$1"
  shift
  echo "==> Running k6: $script"
  docker run --rm -i \
    --network "container:${proxy_cid}" \
    -e BASE_URL="https://127.0.0.1" \
    -e ORIGIN \
    -e SESSION_COOKIE_NAME="__Host-eh_session" \
    -e CSRF_SECRET \
    "$@" \
    "$k6_image" run - < "$script"
}

echo "==> 3/5 Benchmarks: reads, contended_registration, contended_attendee_approval, contended_speaker_approval, file_upload_lifecycle, publish_fanout"
run_k6 deploy/loadtest/reads.js
run_k6 deploy/loadtest/contended_registration.js
run_k6 deploy/loadtest/contended_attendee_approval.js
run_k6 deploy/loadtest/contended_speaker_approval.js
run_k6 deploy/loadtest/file_upload_lifecycle.js
run_k6 deploy/loadtest/publish_fanout.js

echo "==> 4/5 Wait up to 20s for Mailpit deliveries from fan-out to drain"
deadline=$((SECONDS + 20))
while [ $SECONDS -lt $deadline ]; do
  pending="$(psql_owner -tAc "SELECT (SELECT COUNT(*) FROM outbox_events WHERE status IN ('pending', 'processing')) + (SELECT COUNT(*) FROM email_notifications WHERE status IN ('pending', 'sending'))" | tr -d ' \r\n')"
  [ "$pending" = "0" ] && break
  sleep 1
done

echo "==> 5/5 Verifying contended counters, 19.3 + 19.3.6 invariants, V57 query plans, and ops_report"
db_check="$(psql_owner -t -A -F '|' <<'SQL'
WITH cutover AS (
  SELECT COALESCE(
    (SELECT to_timestamp(applied_at) FROM seaql_migrations WHERE version = 'm20261401_000001_attendee_applications'),
    'infinity'::timestamptz
  ) AS ts
)
SELECT
  (SELECT registered_count FROM events WHERE pid = '00000000-0000-4000-9000-000000000001'::uuid),
  (SELECT COUNT(*) FROM event_participations er
     JOIN events e ON e.id = er.event_id
    WHERE e.pid = '00000000-0000-4000-9000-000000000001'::uuid
      AND er.participation_type = 'attendee'
      AND er.status = 'pending'),
  (SELECT registered_count FROM events WHERE pid = '00000000-0000-4000-9000-000000000005'::uuid),
  (SELECT COUNT(*) FROM event_participations er
     JOIN events e ON e.id = er.event_id
    WHERE e.pid = '00000000-0000-4000-9000-000000000005'::uuid
      AND er.participation_type = 'attendee'
      AND er.status = 'registered'),
  (SELECT COUNT(*) FROM event_participations er
     JOIN events e ON e.id = er.event_id
    WHERE e.pid = '00000000-0000-4000-9000-000000000005'::uuid
      AND er.participation_type = 'attendee'
      AND er.status = 'pending'),
  (SELECT approved_speaker_count FROM events WHERE pid = '00000000-0000-4000-9000-000000000003'::uuid),
  (SELECT COUNT(*) FROM event_participations ep
     JOIN events e ON e.id = ep.event_id
    WHERE e.pid = '00000000-0000-4000-9000-000000000003'::uuid
      AND ep.participation_type = 'speaker'
      AND ep.status = 'approved'),
  (SELECT recipients_created FROM outbox_events o
     JOIN events e ON e.id = o.aggregate_id
    WHERE o.aggregate_type = 'event' AND e.pid = '00000000-0000-4000-9000-000000000002'::uuid),
  (SELECT COUNT(*) FROM (
     SELECT e.id FROM events e
     LEFT JOIN event_participations r
       ON r.event_id = e.id AND r.participation_type = 'attendee'
     GROUP BY e.id
     HAVING e.registered_count <> COUNT(r.id) FILTER (WHERE r.status = 'registered')
   ) drift),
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
   ) speaker_drift),
  (SELECT COUNT(*) FROM event_participations p, cutover c
    WHERE p.participation_type = 'attendee' AND p.created_at >= c.ts
      AND NOT EXISTS (SELECT 1 FROM attendee_applications a WHERE a.participation_id = p.id));
SQL
)"
echo "loadtest DB verification (submit_reg_count|submit_pending|appr_cap_count|appr_reg_rows|appr_pending_rows|spk_cap_count|spk_approved_rows|fanout_recipients|drift|missing_outbox|speaker_count_drift|orphan_attendee) = $db_check"
# Fresh DB checks: 50 pending without seat hold, 25/25 approval split, 5/5 speaker split, 60 fan-out recipients, 0 drift/orphan anomalies.
[ "$db_check" = "0|50|25|25|25|5|5|60|0|0|0|0" ] || {
  echo "loadtest DB assertion failed: $db_check" >&2
  exit 1
}

echo "==> V57 EXPLAIN (ANALYZE, BUFFERS) for pending_application_count & API-52 queue"
psql_owner <<'SQL'
EXPLAIN (ANALYZE, BUFFERS)
SELECT e.id, COUNT(*) FILTER (WHERE p.participation_type = 'attendee' AND p.status = 'pending')
  FROM events e
  LEFT JOIN event_participations p
    ON p.event_id = e.id AND p.participation_type = 'attendee' AND p.status = 'pending'
 GROUP BY e.id;

EXPLAIN (ANALYZE, BUFFERS)
SELECT p.id, p.pid, p.registered_at
  FROM event_participations p
 WHERE p.participation_type = 'attendee' AND p.status = 'pending'
 ORDER BY p.registered_at ASC, p.id ASC
 LIMIT 25;
SQL

docker compose --profile tools -f deploy/docker-compose.prod.yml --env-file "$env_file" \
  run --rm --no-deps api task ops_report

echo "LOADTEST SUITE PASSED"
