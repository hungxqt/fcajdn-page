#!/usr/bin/env bash
# Live multi-container Docker Compose `deploy/release.sh --maintenance` rehearsal (`V51`, `BL-08`).
#
# Unlike `test_m5_gate_and_release.sh` (which tests `release.sh` control-flow against real PG 17 with
# a stubbed `docker` CLI), this script boots the full 7-service production Compose topology
# (`postgres`, `mailpit`, `minio`, `minio-init`, `proxy-certs`, `api`, `worker`, `proxy`, `minio-proxy`)
# inside an isolated `COMPOSE_PROJECT_NAME` (`event-platform-v51-rehearsal`) on isolated loopback ports,
# verifies live `app_runtime`/`app_queue` sessions in `pg_stat_activity`, executes a real
# `deploy/release.sh --maintenance` cutover from `v51-prev` -> `v51-next`, and asserts every V51,
# SEC-04, V21, least-privilege DB grant, and `SMOKE_RUN_STORAGE_PROBE=1` post-condition before tearing
# down all containers, networks, and volumes (`down -v`).
#
# Usage:
#   bash deploy/rehearsals/rehearse_v51_live_compose_maintenance.sh \
#     [--prev-image <image-ref>] [--next-image <image-ref>] [--skip-infra-build] \
#     [--run-storage-gate] [--transcript-out <path>]

set -euo pipefail

export MSYS_NO_PATHCONV=1
export MSYS2_ARG_CONV_EXCL="*"

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$root"

prev_source_image=""
next_source_image=""
skip_infra_build=0
run_storage_gate=0
transcript_out=""

while [ $# -gt 0 ]; do
  case "$1" in
    --prev-image) prev_source_image="$2"; shift 2 ;;
    --next-image) next_source_image="$2"; shift 2 ;;
    --skip-infra-build) skip_infra_build=1; shift ;;
    --run-storage-gate) run_storage_gate=1; shift ;;
    --transcript-out) transcript_out="$2"; shift 2 ;;
    -h|--help)
      sed -n '2,18p' "$0"
      exit 0
      ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

export COMPOSE_PROJECT_NAME="${COMPOSE_PROJECT_NAME:-event-platform-v51-rehearsal}"
case "$COMPOSE_PROJECT_NAME" in
  *rehearsal*) ;;
  *)
    echo "refusing to run: COMPOSE_PROJECT_NAME='$COMPOSE_PROJECT_NAME' must contain 'rehearsal'" >&2
    exit 2
    ;;
esac

log() { printf '\n[v51-rehearsal] %s\n' "$*"; }
fail() { printf '\n[v51-rehearsal FAIL] %s\n' "$*" >&2; exit 1; }

tmp_root="$(mktemp -d "/tmp/v51_live_rehearsal.XXXXXX")"
if command -v cygpath >/dev/null 2>&1; then
  tmp_root="$(cygpath -u "$tmp_root")"
fi
env_file="$tmp_root/.env.v51.rehearsal"
m5_dir="$tmp_root/m5"
backup_dir="$tmp_root/backups"
release_log="$tmp_root/maintenance_release.log"
mkdir -p "$m5_dir" "$backup_dir"

https_port="${V51_HTTPS_PORT:-18443}"
http_port="${V51_HTTP_PORT:-18080}"
minio_https_port="${V51_MINIO_HTTPS_PORT:-19443}"
mailpit_port="${V51_MAILPIT_PORT:-28025}"
base_url="https://localhost:${https_port}"

rand_hex() { openssl rand -hex "$1"; }

cat > "$env_file" <<EOF
IMAGE_TAG=v51-prev
INFRA_TAG=1
POSTGRES_DB=event_platform
POSTGRES_SUPERUSER=db_admin
POSTGRES_PASSWORD=$(rand_hex 20)
APP_OWNER_PASSWORD=$(rand_hex 20)
APP_RUNTIME_PASSWORD=$(rand_hex 20)
APP_QUEUE_PASSWORD=$(rand_hex 20)
DB_HOST=postgres
DB_PORT=5432
DB_SSLMODE=require
DB_MAX_CONNECTIONS=10
QUEUE_MAX_CONNECTIONS=5
QUEUE_NUM_WORKERS=2
API_QUEUE_MAX_CONNECTIONS=2
JWT_SECRET=$(openssl rand -base64 64 | tr -d '\r\n')
UNSUBSCRIBE_TOKEN_SECRET=$(rand_hex 32)
HOST=${base_url}
FRONTEND_URL=${base_url}
LOG_LEVEL=info
MAILER_HOST=mailpit
MAILER_PORT=1025
MAILER_TLS=none
MAILER_USER=local
MAILER_PASSWORD=local
MAIL_FROM=Event Platform <no-reply@example.com>
MAIL_DOMAIN=example.com
ALLOW_INSECURE_LOCAL_TRANSPORT=true
STORAGE_PROVIDER=minio
STORAGE_BUCKET=event-platform-v51-slides
STORAGE_REGION=us-east-1
STORAGE_ENDPOINT=https://minio-proxy:9443
STORAGE_PUBLIC_ORIGIN=https://minio-proxy:9443
MINIO_ROOT_USER=v51rootadmin
MINIO_ROOT_PASSWORD=$(rand_hex 20)
STORAGE_ACCESS_KEY_ID=v51appuser
STORAGE_SECRET_ACCESS_KEY=$(rand_hex 20)
PROXY_BIND_ADDR=127.0.0.1
PROXY_HTTPS_PORT=${https_port}
PROXY_HTTP_PORT=${http_port}
PROXY_MINIO_HTTPS_PORT=${minio_https_port}
PROXY_TLS_SAN=DNS:localhost,DNS:minio-proxy,IP:127.0.0.1
MAILPIT_UI_PORT=${mailpit_port}
PROXY_AUTH_RATE=600r/m
PROXY_AUTH_BURST=50
PROXY_API_RATE=3000r/m
PROXY_API_BURST=200
EOF

compose() {
  docker compose --profile local --profile minio -f deploy/docker-compose.prod.yml --env-file "$env_file" "$@"
}

psql_owner() {
  compose run -T --rm --no-deps --entrypoint psql db-grants -X -v ON_ERROR_STOP=1 "$@"
}

created_prev_tag=0
created_next_tag=0
cleanup() {
  set +e
  log "Teardown: stopping and removing isolated project '$COMPOSE_PROJECT_NAME' (down -v)"
  if [ -f "$env_file" ]; then
    docker compose --profile local --profile minio --profile tools \
      -f deploy/docker-compose.prod.yml --env-file "$env_file" down -v --remove-orphans >/dev/null 2>&1 || true
  fi
  [ "$created_prev_tag" = 1 ] && docker image rm event-platform:v51-prev >/dev/null 2>&1 || true
  [ "$created_next_tag" = 1 ] && docker image rm event-platform:v51-next >/dev/null 2>&1 || true
  rm -rf "$tmp_root"
}
trap cleanup EXIT

# Pre-clean any stale state from an interrupted prior rehearsal.
docker compose --profile local --profile minio --profile tools \
  -f deploy/docker-compose.prod.yml --env-file "$env_file" down -v --remove-orphans >/dev/null 2>&1 || true

log "Step 1: Prepare rehearsal images (v51-prev -> v51-next) and boot 'previous' stack"
if [ -n "$prev_source_image" ]; then
  docker image inspect "$prev_source_image" >/dev/null 2>&1 || fail "missing --prev-image '$prev_source_image'"
  docker tag "$prev_source_image" event-platform:v51-prev
  created_prev_tag=1
else
  docker build -t event-platform:v51-prev --build-arg BUILD_SHA=v51-prev .
  created_prev_tag=1
fi

if [ -n "$next_source_image" ]; then
  docker image inspect "$next_source_image" >/dev/null 2>&1 || fail "missing --next-image '$next_source_image'"
  docker tag "$next_source_image" event-platform:v51-next
  created_next_tag=1
else
  docker tag event-platform:v51-prev event-platform:v51-next
  created_next_tag=1
fi

if [ "$skip_infra_build" != 1 ]; then
  compose build postgres proxy
else
  docker image inspect event-platform-postgres:1 >/dev/null 2>&1 || compose build postgres
  docker image inspect event-platform-proxy:1 >/dev/null 2>&1 || compose build proxy
fi

# Bring up Postgres first to record clean-DB M5 disposition before initial deploy.
compose up -d --wait postgres
"$BASH" deploy/m5_gate.sh mark-clean-db --m5-dir "$m5_dir" --env-file "$env_file" --local --minio

"$BASH" deploy/release.sh \
  --env-file "$env_file" \
  --m5-dir "$m5_dir" \
  --backup-dir "$backup_dir" \
  --local \
  --minio \
  --no-build \
  --image-tag v51-prev \
  --base-url "$base_url"

log "Verifying Step 1 running topology & live DB sessions on v51-prev"
for svc in postgres mailpit minio api worker scheduler proxy minio-proxy; do
  cid="$(compose ps -q --status running "$svc" | head -n1)"
  [ -n "$cid" ] || fail "expected service '$svc' to be running after v51-prev release"
done

live_conns_before="$(psql_owner -tAc "SELECT count(*)::bigint FROM pg_stat_activity WHERE datname = current_database() AND pid <> pg_backend_pid() AND usename IN ('app_runtime', 'app_queue')" | tr -d '[:space:]')"
echo "active app_runtime/app_queue sessions before --maintenance: $live_conns_before"
[ "${live_conns_before:-0}" -ge 1 ] || fail "expected >= 1 live app_runtime/app_queue session before --maintenance, got '$live_conns_before'"

log "Step 2: Seed live published event and stage pending schema migration while v51-prev serves traffic"
psql_owner <<'SQL'
INSERT INTO public.users (
  pid, email, password_hash, name, role, status, token_version,
  email_verified_at, created_at, updated_at
) VALUES (
  '00000000-0000-4000-8000-000000005101',
  'v51-admin@example.com',
  '$argon2id$v=19$m=19456,t=2,p=1$c2FsdHNhbHRzYWx0c2FsdA$aGFzaGhhc2hoYXNoaGFzaGhhc2hoYXNoaGFzaGhhc2g',
  'V51 Rehearsal Admin',
  'admin',
  'active',
  0,
  now(),
  now(),
  now()
) ON CONFLICT (email) DO NOTHING;

INSERT INTO public.events (
  pid, title, description, starts_at, ends_at, timezone,
  location_type, venue_name, venue_address, capacity,
  registered_count, status, published_at, created_by, created_at, updated_at
) VALUES (
  '00000000-0000-4000-9000-000000005101',
  'V51 Live Maintenance Cutover Event',
  'Seeded event ensuring public.events is populated for pre-migration pg_dump verification.',
  now() + interval '14 days',
  now() + interval '14 days 3 hours',
  'Asia/Ho_Chi_Minh',
  'in_person',
  'FCAJ Rehearsal Hall',
  'Da Nang, Viet Nam',
  50,
  0,
  'published',
  now(),
  (SELECT id FROM public.users WHERE email = 'v51-admin@example.com'),
  now(),
  now()
) ON CONFLICT (pid) DO NOTHING;
SQL

etag_mig_version="$(psql_owner -tAc "SELECT COALESCE((SELECT version FROM public.seaql_migrations WHERE version LIKE '%etag%' ORDER BY version DESC LIMIT 1), '')" | tr -d '[:space:]')"
pre_cutover_mig_count="$(psql_owner -tAc "SELECT count(*)::bigint FROM public.seaql_migrations" | tr -d '[:space:]')"

if [ -n "$etag_mig_version" ]; then
  log "Reverting additive etag migration ($etag_mig_version) on live DB to exercise re-application during --maintenance"
  psql_owner <<SQL
ALTER TABLE public.speaker_submission_files DROP CONSTRAINT IF EXISTS ck_speaker_submission_files_etag_nonempty;
ALTER TABLE public.speaker_submission_files DROP COLUMN IF EXISTS etag;
DELETE FROM public.seaql_migrations WHERE version = '${etag_mig_version}';
SQL
  pre_cutover_mig_count="$(psql_owner -tAc "SELECT count(*)::bigint FROM public.seaql_migrations" | tr -d '[:space:]')"
fi

log "Step 3: Execute live deploy/release.sh --maintenance cutover to v51-next"
"$BASH" deploy/release.sh \
  --maintenance \
  --no-build \
  --image-tag v51-next \
  --env-file "$env_file" \
  --m5-dir "$m5_dir" \
  --backup-dir "$backup_dir" \
  --local \
  --minio \
  --base-url "$base_url" 2>&1 | tee "$release_log"

if [ -n "$transcript_out" ]; then
  mkdir -p "$(dirname "$transcript_out")"
  cp "$release_log" "$transcript_out"
fi

log "Step 4: Verify all V51 post-conditions"

# 4.1 Transcript & backup artifact checks
grep -q '2a/6 maintenance stop-then-migrate: stopping api, worker, and scheduler cleanly' "$release_log" \
  || fail "transcript missing step 2a/6 stop-then-migrate"
grep -q '2b/6 verifying zero active app_runtime/app_queue sessions in pg_stat_activity' "$release_log" \
  || fail "transcript missing step 2b/6 pg_stat_activity drain verification"
grep -q '2c/6 creating and verifying pre-migration pg_dump backup' "$release_log" \
  || fail "transcript missing step 2c/6 pg_dump backup"
grep -q '3/6 doctor --environment production' "$release_log" \
  || fail "transcript missing step 3/6 production doctor"
grep -q 'SMOKE PASSED' "$release_log" \
  || fail "transcript missing SMOKE PASSED"

dump_file="$(ls -1 "$backup_dir"/pre-migrate-*-v51-next.dump 2>/dev/null | tail -n1 || true)"
[ -n "$dump_file" ] && [ -s "$dump_file" ] || fail "expected non-empty pre-migrate dump in $backup_dir"
[ -s "${dump_file}.toc" ] && grep -q 'TABLE public events' "${dump_file}.toc" \
  || fail "expected .toc containing 'TABLE public events'"
[ -s "${dump_file}.sha256" ] || fail "expected .sha256 checksum file alongside dump"
echo "verified backup artifacts: $(basename "$dump_file") ($(wc -c < "$dump_file" | tr -d '[:space:]') bytes)"

# 4.2 Schema migration & app_runtime least-privilege grants
post_cutover_mig_count="$(psql_owner -tAc "SELECT count(*)::bigint FROM public.seaql_migrations" | tr -d '[:space:]')"
echo "seaql_migrations count: pre=${pre_cutover_mig_count} -> post=${post_cutover_mig_count}"
if [ -n "$etag_mig_version" ]; then
  etag_col_exists="$(psql_owner -tAc "SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_schema='public' AND table_name='speaker_submission_files' AND column_name='etag')" | tr -d '[:space:]')"
  [ "$etag_col_exists" = "t" ] || fail "expected speaker_submission_files.etag to be restored by migrate"
fi
if [ "$prev_source_image" != "$next_source_image" ] || [ -n "$etag_mig_version" ]; then
  [ "$post_cutover_mig_count" -gt "$pre_cutover_mig_count" ] \
    || fail "expected seaql_migrations count to advance during v51-prev -> v51-next upgrade (${pre_cutover_mig_count} -> ${post_cutover_mig_count})"
fi

owner_super="$(psql_owner -tAc "SELECT rolsuper FROM pg_roles WHERE rolname = 'app_owner'" | tr -d '[:space:]')"
[ "$owner_super" = "f" ] || fail "expected app_owner rolsuper=f, got '$owner_super'"

runtime_del_ssf="$(psql_owner -tAc "SELECT has_table_privilege('app_runtime', 'public.speaker_submission_files', 'DELETE')" | tr -d '[:space:]')"
[ "$runtime_del_ssf" = "f" ] || fail "expected app_runtime DELETE on speaker_submission_files to be revoked (got '$runtime_del_ssf')"

runtime_del_users="$(psql_owner -tAc "SELECT has_table_privilege('app_runtime', 'public.users', 'DELETE')" | tr -d '[:space:]')"
[ "$runtime_del_users" = "f" ] || fail "expected app_runtime DELETE on users to be revoked (got '$runtime_del_users')"

# 4.3 Container image & replica count checks
api_ids="$(compose ps -q --status running api)"
worker_ids="$(compose ps -q --status running worker)"
api_count="$(printf '%s\n' "$api_ids" | sed '/^$/d' | wc -l | tr -d '[:space:]')"
worker_count="$(printf '%s\n' "$worker_ids" | sed '/^$/d' | wc -l | tr -d '[:space:]')"
[ "$api_count" = "1" ] || fail "expected 1 running api replica, got $api_count"
[ "$worker_count" = "1" ] || fail "expected 1 running worker replica, got $worker_count"

api_img="$(docker inspect --format '{{.Config.Image}}' "$(printf '%s\n' "$api_ids" | head -n1)")"
worker_img="$(docker inspect --format '{{.Config.Image}}' "$(printf '%s\n' "$worker_ids" | head -n1)")"
[ "$api_img" = "event-platform:v51-next" ] || fail "expected api image event-platform:v51-next, got '$api_img'"
[ "$worker_img" = "event-platform:v51-next" ] || fail "expected worker image event-platform:v51-next, got '$worker_img'"
echo "verified replicas & images: api=${api_count} (${api_img}), worker=${worker_count} (${worker_img})"

# 4.4 Health & routing probes (loopback 200 inside api & proxy; external 403 SEC-04; /api/_health 404 JSON V21)
for route in /_ping /_health /_readiness; do
  compose exec -T api bash -c "exec 3<>/dev/tcp/127.0.0.1/5150 && printf 'GET ${route} HTTP/1.0\r\nHost: localhost\r\n\r\n' >&3 && head -n1 <&3 | grep -q ' 200 '" \
    || fail "api loopback ${route} did not return 200"
  compose exec -T proxy wget -q -O /dev/null --no-check-certificate "https://127.0.0.1${route}" \
    || fail "proxy loopback ${route} did not return 200"

  ext_code="$(curl -sk -o /dev/null -w '%{http_code}' "${base_url}${route}")"
  [ "$ext_code" = "403" ] || fail "external ${route} expected 403 (SEC-04), got ${ext_code}"
  echo "health probe ${route}: api-loopback=200 proxy-loopback=200 external=${ext_code}"
done

for api_probe in /api/_ping /api/_health; do
  probe_body="$tmp_root/api_probe.json"
  api_code="$(curl -sk -o "$probe_body" -w '%{http_code}' "${base_url}${api_probe}")"
  [ "$api_code" = "404" ] || fail "external ${api_probe} expected 404 (V21), got ${api_code}"
  grep -q '"not_found"' "$probe_body" || fail "external ${api_probe} expected JSON not_found, got: $(cat "$probe_body")"
  ! grep -qiE '<!doctype html>|<div id="root">' "$probe_body" || fail "external ${api_probe} leaked SPA HTML"
  echo "api fallback probe ${api_probe}: status=${api_code} body=$(cat "$probe_body")"
done

# 4.5 Extended smoke suite with live TLS MinIO storage probe (`SMOKE_RUN_STORAGE_PROBE=1`)
log "Running extended deploy/smoke.sh with SMOKE_RUN_STORAGE_PROBE=1"
SMOKE_RUN_STORAGE_PROBE=1 \
SMOKE_ENV_FILE="$env_file" \
SMOKE_MAILPIT_URL="http://localhost:${mailpit_port}" \
  "$BASH" deploy/smoke.sh "$base_url"

if [ "$run_storage_gate" = 1 ]; then
  log "Running chained V27/V28/V35 live TLS MinIO storage gate against active rehearsal stack"
  "$BASH" deploy/rehearsals/verify_storage_v27_v28_v35.sh \
    --minio \
    --attach \
    --env-file "$env_file" \
    --base-url "$base_url" \
    --minio-connect-port "$minio_https_port" \
    --mailpit-url "http://localhost:${mailpit_port}"
fi

log "V51 LIVE MULTI-CONTAINER COMPOSE MAINTENANCE REHEARSAL PASSED"
