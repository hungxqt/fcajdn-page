#!/usr/bin/env bash
# Runs ON the EC2 host (as the deploy user, from the compose working dir) via SSM Run Command.
# Pulls the CI-built image from ECR, retags it as `event-platform:<tag>` and hands over to the existing
# `deploy/release.sh --no-build` (migrate, harden grants, doctor, rolling restart, smoke).
#
#   bash deploy/ci/ec2-apply.sh --image <registry>/<repo>:<tag> --tag <tag> \
#        [--env-file deploy/.env.prod] [--maintenance] [--minio|--s3] [--base-url URL] [--keep-images 3]
set -euo pipefail

image=""
tag=""
env_file="deploy/.env.prod"
keep_images=3
release_args=()
while [ $# -gt 0 ]; do
  case "$1" in
    --image) image="$2"; shift 2 ;;
    --tag) tag="$2"; shift 2 ;;
    --env-file) env_file="$2"; shift 2 ;;
    --keep-images) keep_images="$2"; shift 2 ;;
    --maintenance|--minio|--s3) release_args+=("$1"); shift ;;
    --base-url) release_args+=(--base-url "$2"); shift 2 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
[ -n "$image" ] && [ -n "$tag" ] || { echo "--image and --tag are required" >&2; exit 2; }
[ -f "$env_file" ] || { echo "env file not found on host: $(pwd)/$env_file" >&2; exit 2; }

log() { printf '\n==> [ec2-apply] %s\n' "$*"; }
registry="${image%%/*}"
region="$(printf '%s' "$registry" | sed -n 's/^[0-9]*\.dkr\.ecr\.\([a-z0-9-]*\)\.amazonaws\.com.*/\1/p')"
[ -n "$region" ] || { echo "image is not an ECR reference: $image" >&2; exit 2; }

log "pulling ${image}"
aws ecr get-login-password --region "$region" | docker login --username AWS --password-stdin "$registry" >/dev/null
trap 'docker logout "$registry" >/dev/null 2>&1 || true' EXIT
docker pull --quiet "$image"
docker tag "$image" "event-platform:${tag}"
docker rmi "$image" >/dev/null 2>&1 || true # keep only the local name release.sh expects

log "rebuilding proxy image from synced deploy/nginx (cached no-op when unchanged)"
docker compose -f deploy/docker-compose.prod.yml --env-file "$env_file" build proxy

log "release.sh --no-build --image-tag ${tag} ${release_args[*]:-}"
bash deploy/release.sh --no-build --image-tag "$tag" --env-file "$env_file" "${release_args[@]}"

if [ "$keep_images" -gt 0 ] 2>/dev/null; then
  # Newest first; keep the active tag plus the (keep_images - 1) most recent others for rollback.
  old="$(docker images event-platform --format '{{.Tag}}' \
    | grep -Fvx -e "$tag" -e '<none>' -e local | tail -n +"$keep_images" || true)"
  if [ -n "$old" ]; then
    log "pruning old app images: $(echo $old)"
    for t in $old; do docker rmi "event-platform:$t" >/dev/null 2>&1 || true; done
  fi
fi

# Free dangling <none> proxy images left by the proxy rebuild above; tagged rollback images and build cache stay.
docker image prune -f >/dev/null 2>&1 || true

log "event-platform:${tag} is live"
