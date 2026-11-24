#!/usr/bin/env bash
# Release on the VM (design 14.6). Idempotent: running it twice on the same commit changes nothing
# but restarts the containers.
#
#   deploy/release.sh [--env-file deploy/.env.prod.local] [--base-url https://localhost:8443]
#                     [--skip-smoke] [--local] [--minio|--s3] [--maintenance]
#                     [--no-build] [--image-tag <sha>]
#                     [--m5-dir deploy/artifacts/m5] [--m5-gate auto|always|off]
#                     [--backup-dir deploy/backups]
#
# --no-build     skip local docker builds; expect pre-loaded `event-platform:<tag>` (and optional infra
#                images) and apply on-disk `deploy/postgres/harden.sql` as app_owner.
# --image-tag    explicit image tag (defaults to `git rev-parse --short HEAD` when omitted).
#
# --local        the local stack: `--profile local` (starts Mailpit) and a smoke test that registers and
#                verifies a user through it. Without it nothing local is started and smoke needs no inbox
#                (set SMOKE_EMAIL and SMOKE_PASSWORD to also test a login).
# --minio        enable bundled MinIO object storage (`--profile minio`), overriding STORAGE_PROVIDER.
# --s3           use external S3-compatible object storage (no bundled MinIO), overriding STORAGE_PROVIDER.
# --maintenance  stop `api`, `worker`, and `scheduler`, fail closed if app sessions remain in `pg_stat_activity`,
#                create a verified pre-migration `pg_dump`, run `m5_gate.sh verify`, then migrate.
#
# Standard (zero-downtime backward-compatible migrations):
#   1. build and tag the image by commit SHA        4. restart worker and scheduler (graceful stop, new image)
#   2. verify no non-compat migrations pending      5. restart api, wait for /_readiness
#      then migrate as app_owner & harden grants    6. smoke test through the proxy
#   3. doctor --environment production
#
# Standard migrations must be backward compatible with the code that is still running (expand -> migrate
# -> contract); non-backward-compatible transitions (`M1..M5` or schema contractions) require `--maintenance`.
# Rollback: see docs/runbooks/release.md (redeploy previous tag or restore pre-migrate dump; never `db down`).
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
env_file="deploy/.env.prod.local"
base_url=""
smoke=1
local_profile=0
storage_provider=""
maintenance=0
no_build="${RELEASE_SKIP_BUILD:-0}"
image_tag="${RELEASE_IMAGE_TAG:-}"
m5_dir="deploy/artifacts/m5"
m5_gate="auto"
backup_dir="deploy/backups"
stop_timeout="${RELEASE_STOP_TIMEOUT:-45}"
drain_wait_secs="${RELEASE_DRAIN_WAIT_SECS:-5}"
while [ $# -gt 0 ]; do
  case "$1" in
    --env-file) env_file="$2"; shift 2 ;;
    --base-url) base_url="$2"; shift 2 ;;
    --skip-smoke) smoke=0; shift ;;
    --local) local_profile=1; shift ;;
    --minio) storage_provider="minio"; shift ;;
    --s3) storage_provider="s3"; shift ;;
    --maintenance) maintenance=1; shift ;;
    --no-build) no_build=1; shift ;;
    --image-tag) image_tag="$2"; shift 2 ;;
    --m5-dir) m5_dir="$2"; [ "$m5_gate" = "auto" ] && m5_gate="always"; shift 2 ;;
    --m5-gate) m5_gate="$2"; shift 2 ;;
    --backup-dir) backup_dir="$2"; shift 2 ;;
    --stop-timeout) stop_timeout="$2"; shift 2 ;;
    -h|--help)
      sed -n '2,18p' "$0"
      echo "  [--maintenance] [--no-build] [--image-tag TAG] [--m5-dir DIR] [--m5-gate auto|always] [--backup-dir DIR] [--stop-timeout SEC]"
      exit 0
      ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
case "$m5_gate" in
  auto|always) ;;
  *) echo "invalid --m5-gate value: $m5_gate (expected auto|always)" >&2; exit 2 ;;
esac
[ -f "$env_file" ] || { echo "env file not found: $env_file (copy deploy/.env.prod.example)" >&2; exit 2; }

read_env_var() {
  sed -n "s/^$1=//p" "$env_file" | tail -n1 | tr -d '\r' | sed 's/[[:space:]]*#.*$//;s/[[:space:]]*$//;s/^["'"'"']//;s/["'"'"']$//'
}
if [ -z "$storage_provider" ]; then
  storage_provider="$(read_env_var STORAGE_PROVIDER)"
  storage_provider="${storage_provider:-s3}"
fi
case "$storage_provider" in
  s3|minio) ;;
  *) echo "invalid STORAGE_PROVIDER='$storage_provider' in $env_file (expected 's3' or 'minio')" >&2; exit 2 ;;
esac

log() { printf '\n==> %s\n' "$*"; }
if [ -n "$image_tag" ]; then
  sha="$image_tag"
else
  sha="$(git rev-parse --short HEAD)"
fi
if [ -d "$root/.git" ] && [ -n "$(git status --porcelain --untracked-files=no)" ]; then
  echo "warning: working tree has uncommitted changes; the image is tagged $sha but contains them" >&2
fi
export IMAGE_TAG="$sha" # the shell wins over IMAGE_TAG in the env file
compose() {
  local profile=()
  [ "$local_profile" = 1 ] && profile+=(--profile local)
  [ "$storage_provider" = minio ] && profile+=(--profile minio)
  docker compose "${profile[@]}" -f deploy/docker-compose.prod.yml --env-file "$env_file" "$@"
}

psql_owner() {
  compose run -T --rm --no-deps --entrypoint psql db-grants -X -v ON_ERROR_STOP=1 "$@"
}

pg_dump_owner() {
  compose run -T --rm --no-deps --entrypoint pg_dump db-grants "$@"
}

pg_restore_owner() {
  compose run -T --rm --no-deps --entrypoint pg_restore db-grants "$@"
}

calc_sha256_file() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  else
    shasum -a 256 "$1" | awk '{print $1}'
  fi
}

previous="$(compose ps --format '{{.Image}}' api 2>/dev/null | head -n1 || true)"
echo "release: $sha   storage: $storage_provider   maintenance: $maintenance   previous api image: ${previous:-none}"

if [ "$no_build" = 1 ]; then
  log "1/6 verifying pre-loaded image event-platform:$sha (--no-build)"
  docker image inspect "event-platform:$sha" >/dev/null 2>&1 || {
    echo "missing pre-loaded image event-platform:$sha (load it first or omit --no-build)" >&2
    exit 1
  }
else
  log "1/6 build image event-platform:$sha"
  docker build -t "event-platform:$sha" --build-arg "BUILD_SHA=$sha" .
  # Infrastructure images have their own tag (INFRA_TAG): this is a cached no-op unless their files changed.
  compose build postgres proxy
fi

log "2/6 backing services up (postgres, certs${storage_provider:+", storage=$storage_provider"}), pre-migrate gates, migrate as app_owner, harden grants"
compose run --rm --no-deps proxy-certs
backing=(postgres)
[ "$local_profile" = 1 ] && backing+=(mailpit)
[ "$storage_provider" = minio ] && backing+=(minio)
compose up -d --wait "${backing[@]}"
if [ "$storage_provider" = minio ]; then
  compose run --rm --no-deps minio-init
fi

events_exists="$(psql_owner -tAc "SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_schema = 'public' AND table_name = 'events')" | tr -d '[:space:]')"
migrations_exists="$(psql_owner -tAc "SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_schema = 'public' AND table_name = 'seaql_migrations')" | tr -d '[:space:]')"
# Curated registration (Phase 1 wipes the event domain, Phase 2 drops the legacy waitlist schema):
# both are irreversible, so they must only run in a --maintenance window (verified backup first).
pending_non_compat=""
m5_pending=f
if [ "$events_exists" = "t" ]; then
  if [ "$migrations_exists" != "t" ]; then
    pending_non_compat="m20261301_000001_event_participations,m20261302_000001_backfill_speakers,m20261303_000001_transition_user_roles,m20261305_000001_contract_legacy_speaker,m20261401_000001_attendee_applications,m20261402_000001_attendee_notification_types,m20261120_123145_curated_registration_phase1,m20261122_141653_curated_registration_phase2_contract"
    m5_pending=t
  else
    pending_non_compat="$(psql_owner -tAc "
      SELECT COALESCE(string_agg(v, ','), '')
      FROM (VALUES
        ('m20261301_000001_event_participations'),
        ('m20261302_000001_backfill_speakers'),
        ('m20261303_000001_transition_user_roles'),
        ('m20261305_000001_contract_legacy_speaker'),
        ('m20261401_000001_attendee_applications'),
        ('m20261402_000001_attendee_notification_types'),
        ('m20261120_123145_curated_registration_phase1'),
        ('m20261122_141653_curated_registration_phase2_contract')
      ) AS req(v)
      WHERE NOT EXISTS (SELECT 1 FROM public.seaql_migrations m WHERE m.version = req.v)
    " | tr -d '[:space:]')"
    m5_applied="$(psql_owner -tAc "SELECT EXISTS (SELECT 1 FROM public.seaql_migrations WHERE version = 'm20261305_000001_contract_legacy_speaker')" | tr -d '[:space:]')"
    [ "$m5_applied" != "t" ] && m5_pending=t
  fi
fi

if [ "$maintenance" != 1 ] && [ -n "$pending_non_compat" ]; then
  echo "release FAILED CLOSED: non-backward-compatible migration(s) pending ($pending_non_compat) on an existing database." >&2
  echo "Re-run with --maintenance (design 14.6 stop-then-migrate) so api/worker stop, connections drain, backup runs, and gates verify before db migrate." >&2
  exit 1
fi

if [ "$maintenance" = 1 ]; then
  log "2a/6 maintenance stop-then-migrate: stopping api, worker, and scheduler cleanly (timeout=${stop_timeout}s)"
  compose stop -t "$stop_timeout" api worker scheduler
  compose rm -sf api worker scheduler >/dev/null 2>&1 || true

  running_apps="$(compose ps -q --status running api worker scheduler 2>/dev/null || true)"
  if [ -n "$running_apps" ]; then
    echo "maintenance FAILED CLOSED: api/worker/scheduler containers remain running before migrate: $running_apps" >&2
    exit 1
  fi

  log "2b/6 verifying zero active app_runtime/app_queue sessions in pg_stat_activity"
  active_app_conns=0
  attempt=0
  while [ "$attempt" -le "$drain_wait_secs" ]; do
    active_app_conns="$(psql_owner -tAc "SELECT count(*)::bigint FROM pg_stat_activity WHERE datname = current_database() AND pid <> pg_backend_pid() AND usename IN ('app_runtime', 'app_queue')" | tr -d '[:space:]')"
    if [ "$active_app_conns" = "0" ]; then
      break
    fi
    attempt=$((attempt + 1))
    [ "$attempt" -le "$drain_wait_secs" ] && sleep 1
  done
  if [ "$active_app_conns" != "0" ]; then
    echo "maintenance FAILED CLOSED: $active_app_conns app_runtime/app_queue session(s) still connected in pg_stat_activity:" >&2
    psql_owner -c "SELECT pid, usename, state, application_name, client_addr, backend_start FROM pg_stat_activity WHERE datname = current_database() AND pid <> pg_backend_pid() AND usename IN ('app_runtime', 'app_queue')" >&2 || true
    exit 1
  fi

  if [ "$events_exists" = "t" ]; then
    log "2c/6 creating and verifying pre-migration pg_dump backup"
    mkdir -p "$backup_dir"
    backup_ts="$(date -u +%Y%m%dT%H%M%SZ)"
    backup_file="$backup_dir/pre-migrate-${backup_ts}-${sha}.dump"
    pg_dump_owner -Fc --no-owner --no-acl > "$backup_file"
    [ -s "$backup_file" ] || { echo "maintenance FAILED CLOSED: pre-migration pg_dump produced empty file: $backup_file" >&2; exit 1; }
    pg_restore_owner -l < "$backup_file" > "$backup_file.toc"
    grep -q 'TABLE public events' "$backup_file.toc" || { echo "maintenance FAILED CLOSED: pg_dump TOC missing 'TABLE public events' in $backup_file" >&2; exit 1; }
    backup_sha="$(calc_sha256_file "$backup_file")"
    printf '%s  %s\n' "$backup_sha" "$(basename "$backup_file")" > "$backup_file.sha256"
    pre_release_backup_size="$(wc -c < "$backup_file" | tr -d ' ')"
    pre_release_backup_sha="$backup_sha"
    pre_release_backup_completed_at="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
    log "verified backup: $backup_file (sha256=$backup_sha)"
  else
    log "2c/6 clean database detected (public.events absent); skipping pre-migration pg_dump"
  fi
fi

if [ "$m5_gate" = "always" ] || [ "$m5_pending" = "t" ]; then
  log "2d/6 running pre-migrate M5 manifest + disposition gate ($m5_dir)"
  gate_args=(--m5-dir "$m5_dir" --env-file "$env_file")
  [ "$local_profile" = 1 ] && gate_args+=(--local)
  [ "$storage_provider" = minio ] && gate_args+=(--minio)
  "$BASH" "$root/deploy/m5_gate.sh" verify "${gate_args[@]}"
fi

compose run --rm --no-deps migrate
has_queue_table="$(psql_owner -tAc "SELECT 1 FROM pg_tables WHERE schemaname = 'loco_queue' AND tablename = 'pg_loco_queue'" | tr -d '[:space:]')"
if [ "$has_queue_table" != "1" ]; then
  # Cold first deploy: Loco creates loco_queue.pg_loco_queue on first worker/api boot, not in `db migrate`.
  compose up -d --no-deps worker
  for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do
    if psql_owner -tAc "SELECT 1 FROM pg_tables WHERE schemaname = 'loco_queue' AND tablename = 'pg_loco_queue'" | grep -q 1; then
      break
    fi
    sleep 1
  done
  if [ "$maintenance" = 1 ]; then
    compose stop -t "$stop_timeout" worker
  fi
fi
compose run --rm --no-deps db-grants
if [ "$no_build" = 1 ] && [ -f "$root/deploy/postgres/harden.sql" ]; then
  # Pre-built deploys do not rebuild postgres/db-grants by default; replay on-disk harden.sql idempotently.
  psql_owner < "$root/deploy/postgres/harden.sql"
fi

if [ -n "${pre_release_backup_sha:-}" ]; then
  has_backup_runs="$(psql_owner -tAc "SELECT to_regclass('public.backup_runs') IS NOT NULL" | tr -d '[:space:]')"
  if [ "$has_backup_runs" = "t" ]; then
    psql_owner -v ON_ERROR_STOP=1 \
      -v ts="$pre_release_backup_completed_at" \
      -v sz="$pre_release_backup_size" \
      -v sha="$pre_release_backup_sha" <<'SQL'
INSERT INTO public.backup_runs (backup_kind, completed_at, size_bytes, sha256, toc_verified)
VALUES ('pre_release', (:'ts')::timestamptz, (:'sz')::bigint, :'sha', true);
DELETE FROM public.backup_runs WHERE completed_at < now() - interval '365 days';
SQL
  fi
fi

log "3/6 doctor --environment production"
compose run --rm --no-deps doctor

log "4/6 restart worker and scheduler"
compose up -d --no-deps --force-recreate worker scheduler

if [ "$storage_provider" = s3 ]; then
  # Stop any previously running bundled MinIO services when switching back to external S3 (keeps miniodata volume intact).
  docker compose --profile minio -f deploy/docker-compose.prod.yml --env-file "$env_file" rm -sf minio minio-init minio-proxy >/dev/null 2>&1 || true
fi

log "5/6 restart api and proxy (wait for /_readiness)"
compose up -d --no-deps --force-recreate --wait api
tickets_table_exists="$(psql_owner -tAc "SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_schema = 'public' AND table_name = 'event_tickets')" | tr -d '[:space:]')"
if [ "$tickets_table_exists" = "t" ]; then
  log "5a/6 backfilling eligible event tickets (idempotent)"
  compose exec -T api ./event_platform-cli task backfill_event_tickets
fi
proxies=(proxy)
[ "$storage_provider" = minio ] && proxies+=(minio-proxy)
compose up -d --no-deps --force-recreate --wait "${proxies[@]}"
# nginx re-resolves `api`/`minio` every few seconds, reload applies changes at once.
compose exec -T proxy nginx -s reload
if [ "$storage_provider" = minio ]; then
  compose exec -T minio-proxy nginx -s reload
fi

if [ "$smoke" = 1 ]; then
  log "6/6 smoke test through the proxy"
  export SMOKE_ENV_FILE="${SMOKE_ENV_FILE:-$env_file}"
  if [ -z "$base_url" ]; then
    port="$(sed -n 's/^PROXY_HTTPS_PORT=\([0-9]*\).*/\1/p' "$env_file" | head -n1)"
    base_url="https://localhost:${port:-8443}"
  fi
  if [ "$local_profile" = 1 ]; then
    mailpit_port="$(sed -n 's/^MAILPIT_UI_PORT=\([0-9]*\).*/\1/p' "$env_file" | head -n1)"
    export SMOKE_MAILPIT_URL="${SMOKE_MAILPIT_URL:-http://localhost:${mailpit_port:-18025}}"
  fi
  deploy/smoke.sh "$base_url"
else
  log "6/6 smoke test skipped"
fi

log "release $sha done"
