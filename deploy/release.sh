#!/usr/bin/env bash
# Release on the VM (design 14.6). Idempotent: running it twice on the same commit changes nothing
# but restarts the containers.
#
#   deploy/release.sh [--env-file deploy/.env.prod.local] [--base-url https://localhost:8443] [--skip-smoke] [--local] [--minio|--s3]
#
# --local  the local stack: `--profile local` (starts Mailpit) and a smoke test that registers and
#          verifies a user through it. Without it nothing local is started and smoke needs no inbox
#          (set SMOKE_EMAIL and SMOKE_PASSWORD to also test a login).
# --minio  enable bundled MinIO object storage (`--profile minio`), overriding STORAGE_PROVIDER.
# --s3     use external S3-compatible object storage (no bundled MinIO), overriding STORAGE_PROVIDER.
#
# 1. build and tag the image by commit SHA        4. restart worker (graceful stop, new image)
# 2. migrate as app_owner, then harden grants     5. restart api, wait for /_readiness
# 3. doctor --environment production              6. smoke test through the proxy
#
# Migrations must be backward compatible with the code that is still running (expand -> migrate ->
# contract): the old api serves traffic while the new schema is applied. Rollback: see
# docs/runbooks/release.md (redeploy the previous tag; never roll a migration back automatically).
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"
env_file="deploy/.env.prod.local"
base_url=""
smoke=1
local_profile=0
storage_provider=""
while [ $# -gt 0 ]; do
  case "$1" in
    --env-file) env_file="$2"; shift 2 ;;
    --base-url) base_url="$2"; shift 2 ;;
    --skip-smoke) smoke=0; shift ;;
    --local) local_profile=1; shift ;;
    --minio) storage_provider="minio"; shift ;;
    --s3) storage_provider="s3"; shift ;;
    -h|--help) sed -n '2,15p' "$0"; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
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
sha="$(git rev-parse --short HEAD)"
if [ -n "$(git status --porcelain --untracked-files=no)" ]; then
  echo "warning: working tree has uncommitted changes; the image is tagged $sha but contains them" >&2
fi
export IMAGE_TAG="$sha" # the shell wins over IMAGE_TAG in the env file
compose() {
  local profile=()
  [ "$local_profile" = 1 ] && profile+=(--profile local)
  [ "$storage_provider" = minio ] && profile+=(--profile minio)
  docker compose "${profile[@]}" -f deploy/docker-compose.prod.yml --env-file "$env_file" "$@"
}

previous="$(compose ps --format '{{.Image}}' api 2>/dev/null | head -n1 || true)"
echo "release: $sha   storage: $storage_provider   previous api image: ${previous:-none}"

log "1/6 build image event-platform:$sha"
docker build -t "event-platform:$sha" --build-arg "BUILD_SHA=$sha" .
# Infrastructure images have their own tag (INFRA_TAG): this is a cached no-op unless their files changed.
compose build postgres proxy

log "2/6 backing services up (postgres, certs${storage_provider:+", storage=$storage_provider"}), migrate as app_owner, harden grants"
compose run --rm --no-deps proxy-certs
backing=(postgres)
[ "$local_profile" = 1 ] && backing+=(mailpit)
[ "$storage_provider" = minio ] && backing+=(minio)
compose up -d --wait "${backing[@]}"
if [ "$storage_provider" = minio ]; then
  compose run --rm --no-deps minio-init
fi
compose run --rm --no-deps migrate
if [ -z "$previous" ]; then
  # Cold first deploy: Loco creates loco_queue.pg_loco_queue on first worker/api boot, not in `db migrate`.
  compose up -d --no-deps worker
  for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do
    if compose run --rm --no-deps --entrypoint psql db-grants -tAc \
      "SELECT 1 FROM pg_tables WHERE schemaname = 'loco_queue' AND tablename = 'pg_loco_queue'" | grep -q 1; then
      break
    fi
    sleep 1
  done
fi
compose run --rm --no-deps db-grants

log "3/6 doctor --environment production"
compose run --rm --no-deps doctor

log "4/6 restart worker (exactly one replica)"
compose up -d --no-deps --force-recreate worker

if [ "$storage_provider" = s3 ]; then
  # Stop any previously running bundled MinIO services when switching back to external S3 (keeps miniodata volume intact).
  docker compose --profile minio -f deploy/docker-compose.prod.yml --env-file "$env_file" rm -sf minio minio-init minio-proxy >/dev/null 2>&1 || true
fi

log "5/6 restart api and proxy (wait for /_readiness)"
compose up -d --no-deps --force-recreate --wait api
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
