#!/usr/bin/env bash
# Run WS-C k6 load benchmarks against the local `--profile local` production stack,
# verifying design 3.2 latencies, capacity serialization (no oversell), publish fan-out,
# post-load 19.3 invariants, and `ops_report`.
#
#   deploy/loadtest/run.sh [--env-file deploy/.env.prod.local]
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$root"

env_file="deploy/.env.prod.local"
k6_image="${K6_IMAGE:-grafana/k6:0.54.0@sha256:1f40432b1cbe7234e977f96c362c9bc550a2d2b583d014dd8669fe40d3e9e755}"

while [ $# -gt 0 ]; do
  case "$1" in
    --env-file) env_file="$2"; shift 2 ;;
    -h|--help) sed -n '2,8p' "$0"; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

[ -f "$env_file" ] || { echo "env file not found: $env_file" >&2; exit 2; }

env_val() {
  sed -n "s/^$1=//p" "$env_file" | head -n1 | tr -d '\r'
}

sha="$(git rev-parse --short HEAD)"
export IMAGE_TAG="${IMAGE_TAG:-$sha}"
# Secrets travel as exported env vars and `-e NAME` pass-through, never as `-e NAME=value`
# arguments that would show up in process listings.
JWT_SECRET="$(env_val JWT_SECRET)"
PGPASSWORD="$(env_val APP_OWNER_PASSWORD)"
export JWT_SECRET PGPASSWORD
pg_db="$(env_val POSTGRES_DB)"
pg_db="${pg_db:-event_platform}"
sslmode="$(env_val DB_SSLMODE)"
sslmode="${sslmode:-require}"

[ -n "$JWT_SECRET" ] && [ -n "$PGPASSWORD" ] || {
  echo "JWT_SECRET or APP_OWNER_PASSWORD missing in $env_file" >&2
  exit 2
}

compose() {
  docker compose --profile local -f deploy/docker-compose.prod.yml --env-file "$env_file" "$@"
}

echo "==> 1/5 Ensure stack is deployed and proxy limits are elevated for benchmark"
if [ -z "$(compose ps -q api 2>/dev/null)" ]; then
  deploy/release.sh --env-file "$env_file" --local --skip-smoke
fi
running_img="$(compose ps --format '{{.Image}}' api 2>/dev/null | head -n1 || true)"
if [ -n "$running_img" ] && [[ "$running_img" == *:* ]]; then
  export IMAGE_TAG="${running_img##*:}"
fi
# Restore the production proxy limits however the run ends.
restore_proxy() {
  echo "==> Restoring default proxy rate limits"
  compose up -d --no-deps --wait --force-recreate proxy >/dev/null 2>&1     || echo "WARNING: failed to restore proxy limits; recreate the proxy by hand" >&2
}
trap restore_proxy EXIT
PROXY_API_RATE=10000r/s PROXY_API_BURST=5000 compose up -d --no-deps --wait --force-recreate proxy
compose up -d --no-deps --wait worker api

echo "==> 2/5 Seeding load-test users, events, and preferences as app_owner"
compose exec -T \
  -e PGPASSWORD \
  -e PGSSLMODE="$sslmode" \
  postgres psql -v ON_ERROR_STOP=1 -h 127.0.0.1 -U app_owner -d "$pg_db" < deploy/loadtest/seed.sql

proxy_cid="$(compose ps -q proxy)"
[ -n "$proxy_cid" ] || { echo "proxy container not found" >&2; exit 1; }

run_k6() {
  local script="$1"
  shift
  echo "==> Running k6: $script"
  docker run --rm -i \
    --network "container:${proxy_cid}" \
    -e BASE_URL="https://127.0.0.1" \
    -e JWT_SECRET \
    "$@" \
    "$k6_image" run - < "$script"
}

echo "==> 3/5 Benchmarks: reads, contended_registration, publish_fanout"
run_k6 deploy/loadtest/reads.js
run_k6 deploy/loadtest/contended_registration.js
run_k6 deploy/loadtest/publish_fanout.js

echo "==> 4/5 Wait up to 20s for Mailpit deliveries from fan-out to drain"
deadline=$((SECONDS + 20))
while [ $SECONDS -lt $deadline ]; do
  pending="$(compose exec -T -e PGPASSWORD -e PGSSLMODE="$sslmode" postgres \
    psql -tAc "SELECT COUNT(*) FROM email_notifications WHERE status IN ('pending', 'sending')" \
    -h 127.0.0.1 -U app_owner -d "$pg_db" | tr -d ' \r\n')"
  [ "$pending" = "0" ] && break
  sleep 1
done

echo "==> 5/5 Verifying contended registration counter, 19.3 invariants, and ops_report"
db_check="$(compose exec -T -e PGPASSWORD -e PGSSLMODE="$sslmode" postgres \
  psql -t -A -F '|' -h 127.0.0.1 -U app_owner -d "$pg_db" <<'SQL'
SELECT
  (SELECT registered_count FROM events WHERE pid = '00000000-0000-4000-9000-000000000001'::uuid),
  (SELECT COUNT(*) FROM event_registrations er
     JOIN events e ON e.id = er.event_id
    WHERE e.pid = '00000000-0000-4000-9000-000000000001'::uuid AND er.status = 'registered'),
  (SELECT recipients_created FROM outbox_events o
     JOIN events e ON e.id = o.aggregate_id
    WHERE o.aggregate_type = 'event' AND e.pid = '00000000-0000-4000-9000-000000000002'::uuid),
  (SELECT COUNT(*) FROM (
     SELECT e.id FROM events e
     LEFT JOIN event_registrations r ON r.event_id = e.id
     GROUP BY e.id
     HAVING e.registered_count <> COUNT(r.id) FILTER (WHERE r.status = 'registered')
   ) drift),
  (SELECT COUNT(*) FROM events e
    WHERE e.status IN ('published', 'cancelled', 'completed')
      AND e.published_at > now() - interval '30 days'
      AND NOT EXISTS (SELECT 1 FROM outbox_events o WHERE o.dedupe_key = 'event.published:' || e.id::text)),
  (SELECT COUNT(*) FROM users u
    WHERE u.role = 'speaker'
      AND NOT EXISTS (SELECT 1 FROM speaker_profiles p WHERE p.user_id = u.id));
SQL
)"
echo "loadtest DB verification (cap_count|reg_rows|fanout_recipients|drift|missing_outbox|speaker_no_profile) = $db_check"
echo "$db_check" | grep -qE '^25\|25\|[6-9][0-9]\|0\|0\|0$|^25\|25\|[1-9][0-9]{2,}\|0\|0\|0$' || {
  echo "loadtest DB assertion failed: $db_check" >&2
  exit 1
}

docker compose --profile tools -f deploy/docker-compose.prod.yml --env-file "$env_file" run --rm --no-deps api task ops_report

echo "LOADTEST SUITE PASSED"
