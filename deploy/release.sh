#!/usr/bin/env bash
# Release on the VM (design 14.6). Idempotent: running it twice on the same commit changes nothing
# but restarts the containers.
#
#   deploy/release.sh [--env-file deploy/.env.prod.local] [--base-url https://localhost:8443] [--skip-smoke]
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
while [ $# -gt 0 ]; do
  case "$1" in
    --env-file) env_file="$2"; shift 2 ;;
    --base-url) base_url="$2"; shift 2 ;;
    --skip-smoke) smoke=0; shift ;;
    -h|--help) sed -n '2,15p' "$0"; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
[ -f "$env_file" ] || { echo "env file not found: $env_file (copy deploy/.env.prod.example)" >&2; exit 2; }

log() { printf '\n==> %s\n' "$*"; }
sha="$(git rev-parse --short HEAD)"
if [ -n "$(git status --porcelain --untracked-files=no)" ]; then
  echo "warning: working tree has uncommitted changes; the image is tagged $sha but contains them" >&2
fi
export IMAGE_TAG="$sha" # the shell wins over IMAGE_TAG in the env file
compose() { docker compose -f deploy/docker-compose.prod.yml --env-file "$env_file" "$@"; }

previous="$(compose ps --format '{{.Image}}' api 2>/dev/null | head -n1 || true)"
echo "release: $sha   previous api image: ${previous:-none}"

log "1/6 build image event-platform:$sha"
docker build -t "event-platform:$sha" --build-arg "BUILD_SHA=$sha" .
compose build postgres proxy

log "2/6 database up, migrate as app_owner, harden grants"
compose up -d --wait postgres mailpit
compose run --rm --no-deps migrate
compose run --rm --no-deps db-grants

log "3/6 doctor --environment production"
compose run --rm --no-deps doctor

log "4/6 restart worker (exactly one replica)"
compose up -d --no-deps --force-recreate worker

log "5/6 restart api and proxy (wait for /_readiness)"
compose up -d --no-deps --force-recreate --wait api
compose up -d --no-deps --wait proxy

if [ "$smoke" = 1 ]; then
  log "6/6 smoke test through the proxy"
  if [ -z "$base_url" ]; then
    port="$(sed -n 's/^PROXY_HTTPS_PORT=\([0-9]*\).*/\1/p' "$env_file" | head -n1)"
    base_url="https://localhost:${port:-8443}"
  fi
  mailpit_port="$(sed -n 's/^MAILPIT_UI_PORT=\([0-9]*\).*/\1/p' "$env_file" | head -n1)"
  MAILPIT_API_URL="${MAILPIT_API_URL:-http://localhost:${mailpit_port:-18025}}" deploy/smoke.sh "$base_url"
else
  log "6/6 smoke test skipped"
fi

log "release $sha done"
