#!/usr/bin/env bash
# Build compiled runtime Docker images locally and deploy them to a remote Docker VM over SSH,
# WITHOUT pulling source code from GitHub or shipping src/ / frontend/src/ / .git/ to the server.
#
#   deploy/remote-deploy.sh --host <ip-or-host> --key <path/to/key.pem> [options]
#
# Or put non-secret host defaults in gitignored `deploy/.env.remote.local` (see `deploy/.env.remote.example`):
#   deploy/remote-deploy.sh [--maintenance] [--minio|--s3] [--dry-run]
#
# Options:
#   --host HOST          Remote server IP/hostname (or DEPLOY_HOST)
#   --user USER          SSH username (or DEPLOY_USER, default: ec2-user)
#   --key PATH           SSH private key file (or DEPLOY_SSH_KEY)
#   --port PORT          SSH port (or DEPLOY_SSH_PORT, default: 22)
#   --remote-dir DIR     Remote compose working dir (or DEPLOY_REMOTE_DIR, default: fcajdn-page)
#   --env-file FILE      Env file path on remote relative to --remote-dir (default: deploy/.env.prod)
#   --tag TAG            Image tag / BUILD_SHA (default: `git rev-parse --short HEAD`)
#   --platform PLAT      Target Docker platform (default: auto-detected from remote `uname -m`)
#   --maintenance        Run stop-then-migrate (`deploy/release.sh --maintenance`)
#   --with-infra         Also build and ship `event-platform-postgres` & `event-platform-proxy`
#   --minio | --s3       Override STORAGE_PROVIDER on release.sh
#   --local              Forward `--local` profile to release.sh
#   --base-url URL       Base URL for post-deploy smoke test (default: let release.sh probe localhost)
#   --skip-smoke         Skip post-deploy smoke test
#   --m5-dir DIR         Forward `--m5-dir` to release.sh
#   --m5-gate MODE       Forward `--m5-gate auto|always` to release.sh
#   --backup-dir DIR     Forward `--backup-dir` to release.sh
#   --keep-images N      Keep N most recent `event-platform:<tag>` images on remote (default: 3; 0=skip)
#   --allow-dirty        Allow building with uncommitted local working tree changes
#   --dry-run            Validate SSH/remote state and print the plan without building or modifying anything
set -euo pipefail

export MSYS_NO_PATHCONV=1

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

load_local_cfg() {
  local cfg="$root/deploy/.env.remote.local"
  [ -f "$cfg" ] || return 0
  local line key val
  while IFS= read -r line || [ -n "$line" ]; do
    line="${line%$'\r'}"
    case "$line" in
      ''|\#*) continue ;;
    esac
    key="${line%%=*}"
    val="${line#*=}"
    val="${val%\"}"
    val="${val#\"}"
    val="${val%\'}"
    val="${val#\'}"
    case "$key" in
      DEPLOY_HOST) host="${host:-$val}" ;;
      DEPLOY_USER) user="${user:-$val}" ;;
      DEPLOY_SSH_KEY) ssh_key="${ssh_key:-$val}" ;;
      DEPLOY_SSH_PORT) ssh_port="${ssh_port:-$val}" ;;
      DEPLOY_REMOTE_DIR) remote_dir="${remote_dir:-$val}" ;;
      DEPLOY_ENV_FILE) remote_env_file="${remote_env_file:-$val}" ;;
      DEPLOY_STORAGE_PROVIDER) storage_provider="${storage_provider:-$val}" ;;
      DEPLOY_BASE_URL) base_url="${base_url:-$val}" ;;
      DEPLOY_KEEP_IMAGES) keep_images="${keep_images:-$val}" ;;
    esac
  done < "$cfg"
}

host="${DEPLOY_HOST:-}"
user="${DEPLOY_USER:-}"
ssh_key="${DEPLOY_SSH_KEY:-}"
ssh_port="${DEPLOY_SSH_PORT:-}"
remote_dir="${DEPLOY_REMOTE_DIR:-}"
remote_env_file="${DEPLOY_ENV_FILE:-}"
storage_provider="${DEPLOY_STORAGE_PROVIDER:-}"
base_url="${DEPLOY_BASE_URL:-}"
keep_images="${DEPLOY_KEEP_IMAGES:-}"

load_local_cfg

user="${user:-ec2-user}"
ssh_port="${ssh_port:-22}"
remote_dir="${remote_dir:-fcajdn-page}"
remote_env_file="${remote_env_file:-deploy/.env.prod}"
keep_images="${keep_images:-3}"

tag=""
platform=""
maintenance=0
with_infra=0
local_profile=0
skip_smoke=0
m5_dir=""
m5_gate=""
backup_dir=""
allow_dirty=0
dry_run=0

while [ $# -gt 0 ]; do
  case "$1" in
    --host) host="$2"; shift 2 ;;
    --user) user="$2"; shift 2 ;;
    --key) ssh_key="$2"; shift 2 ;;
    --port) ssh_port="$2"; shift 2 ;;
    --remote-dir) remote_dir="$2"; shift 2 ;;
    --env-file) remote_env_file="$2"; shift 2 ;;
    --tag) tag="$2"; shift 2 ;;
    --platform) platform="$2"; shift 2 ;;
    --maintenance) maintenance=1; shift ;;
    --with-infra) with_infra=1; shift ;;
    --minio) storage_provider="minio"; shift ;;
    --s3) storage_provider="s3"; shift ;;
    --local) local_profile=1; shift ;;
    --base-url) base_url="$2"; shift 2 ;;
    --skip-smoke) skip_smoke=1; shift ;;
    --m5-dir) m5_dir="$2"; shift 2 ;;
    --m5-gate) m5_gate="$2"; shift 2 ;;
    --backup-dir) backup_dir="$2"; shift 2 ;;
    --keep-images) keep_images="$2"; shift 2 ;;
    --allow-dirty) allow_dirty=1; shift ;;
    --dry-run) dry_run=1; shift ;;
    -h|--help)
      sed -n '2,29p' "$0"
      exit 0
      ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

[ -n "$host" ] || { echo "missing --host (or DEPLOY_HOST in deploy/.env.remote.local)" >&2; exit 2; }
[ -n "$ssh_key" ] || { echo "missing --key (or DEPLOY_SSH_KEY in deploy/.env.remote.local)" >&2; exit 2; }
[ -f "$ssh_key" ] || { echo "SSH key file not found: $ssh_key" >&2; exit 2; }
case "$keep_images" in
  ''|*[!0-9]*) echo "invalid --keep-images value: $keep_images" >&2; exit 2 ;;
esac

for cmd in docker ssh tar gzip; do
  command -v "$cmd" >/dev/null 2>&1 || { echo "missing required tool: $cmd" >&2; exit 1; }
done

if [ -z "$tag" ]; then
  tag="$(git rev-parse --short HEAD)"
fi
if [ "$allow_dirty" != 1 ] && [ -n "$(git status --porcelain)" ]; then
  echo "refusing to deploy dirty working tree (commit first, or pass --allow-dirty)." >&2
  git status --short >&2
  exit 1
fi

log() { printf '\n==> %s\n' "$*"; }

ssh_args=(
  -i "$ssh_key"
  -p "$ssh_port"
  -o BatchMode=yes
  -o ConnectTimeout=15
  -o ServerAliveInterval=30
  -o StrictHostKeyChecking=accept-new
)
remote_ssh() {
  ssh "${ssh_args[@]}" "${user}@${host}" "$@"
}

# Quote remote_dir safely while allowing simple `~/path` or relative paths without local globbing.
case "$remote_dir" in
  /*) remote_dir_q="$(printf '%q' "$remote_dir")" ;;
  ~/*) remote_dir_q="\$HOME/$(printf '%q' "${remote_dir#~/}")" ;;
  ~) remote_dir_q="\$HOME" ;;
  *) remote_dir_q="\$HOME/$(printf '%q' "$remote_dir")" ;;
esac

log "1/5 inspecting remote target ${user}@${host} (${remote_dir})"
probe_out="$(remote_ssh "set -euo pipefail
  mkdir -p ${remote_dir_q}
  cd ${remote_dir_q}
  [ -f $(printf '%q' "$remote_env_file") ] || { echo 'MISSING_ENV_FILE' >&2; exit 3; }
  docker info >/dev/null 2>&1 || { echo 'DOCKER_UNAVAILABLE' >&2; exit 4; }
  arch=\"\$(uname -m)\"
  prev_img=\"\$(docker compose -f deploy/docker-compose.prod.yml --env-file $(printf '%q' "$remote_env_file") ps --format '{{.Image}}' api 2>/dev/null | head -n1 || true)\"
  echo \"ARCH=\$arch\"
  echo \"PREV_IMAGE=\$prev_img\"
  df -h / | awk 'NR==2 {print \"DISK_AVAIL=\" \$4 \" USED=\" \$5}'
")"
remote_arch="$(printf '%s\n' "$probe_out" | sed -n 's/^ARCH=//p' | head -n1)"
prev_image="$(printf '%s\n' "$probe_out" | sed -n 's/^PREV_IMAGE=//p' | head -n1)"
disk_info="$(printf '%s\n' "$probe_out" | sed -n 's/^DISK_AVAIL=//p' | head -n1)"

if [ -z "$platform" ]; then
  case "$remote_arch" in
    x86_64|amd64) platform="linux/amd64" ;;
    aarch64|arm64) platform="linux/arm64" ;;
    *) echo "unsupported remote arch '$remote_arch'; specify --platform explicitly" >&2; exit 1 ;;
  esac
fi

infra_tag="$(remote_ssh "cd ${remote_dir_q} && sed -n 's/^INFRA_TAG=//p' $(printf '%q' "$remote_env_file") | tail -n1 | tr -d '\r'")"
infra_tag="${infra_tag:-1}"

release_args=(--no-build --image-tag "$tag" --env-file "$remote_env_file")
[ "$maintenance" = 1 ] && release_args+=(--maintenance)
[ "$local_profile" = 1 ] && release_args+=(--local)
[ "$storage_provider" = "minio" ] && release_args+=(--minio)
[ "$storage_provider" = "s3" ] && release_args+=(--s3)
[ "$skip_smoke" = 1 ] && release_args+=(--skip-smoke)
[ -n "$base_url" ] && release_args+=(--base-url "$base_url")
[ -n "$m5_dir" ] && release_args+=(--m5-dir "$m5_dir")
[ -n "$m5_gate" ] && release_args+=(--m5-gate "$m5_gate")
[ -n "$backup_dir" ] && release_args+=(--backup-dir "$backup_dir")

echo "  target:         ${user}@${host}:${ssh_port} -> ${remote_dir}"
echo "  platform/arch:  ${platform} (remote=${remote_arch})"
echo "  image tag:      event-platform:${tag} (previous=${prev_image:-none})"
echo "  infra images:   with_infra=${with_infra} (INFRA_TAG=${infra_tag})"
echo "  disk available: ${disk_info:-unknown}"
echo "  release cmd:    deploy/release.sh ${release_args[*]}"

if [ "$dry_run" = 1 ]; then
  log "dry-run complete (no build or remote changes made)"
  exit 0
fi

log "2/5 building compiled runtime image event-platform:${tag} (${platform}) locally"
docker build --platform "$platform" -t "event-platform:$tag" --build-arg "BUILD_SHA=$tag" .

images_to_send=("event-platform:$tag")
if [ "$with_infra" = 1 ]; then
  docker build --platform "$platform" -t "event-platform-postgres:$infra_tag" ./deploy/postgres
  docker build --platform "$platform" -t "event-platform-proxy:$infra_tag" ./deploy/nginx
  images_to_send+=("event-platform-postgres:$infra_tag" "event-platform-proxy:$infra_tag")
fi

log "3/5 syncing deploy runtime scripts & compose config ONLY (zero source code, keeping .env/backups/artifacts)"
deploy_runtime_paths=(
  deploy/docker-compose.prod.yml
  deploy/release.sh
  deploy/smoke.sh
  deploy/m5_gate.sh
  deploy/restore.sh
  deploy/backup.sh
  deploy/monitoring/queries.sql
  deploy/postgres
  deploy/nginx
)
tar -C "$root" -cf - "${deploy_runtime_paths[@]}" | remote_ssh "set -euo pipefail
  cd ${remote_dir_q}
  tar -xf -
  for f in deploy/release.sh deploy/smoke.sh deploy/m5_gate.sh deploy/restore.sh deploy/backup.sh deploy/docker-compose.prod.yml deploy/monitoring/queries.sql deploy/postgres/* deploy/nginx/*; do
    [ -f \"\$f\" ] || continue
    case \"\$f\" in
      *.sh|*.sql|*.yml|*.conf|*.template|*/Dockerfile)
        sed -i 's/\r\$//' \"\$f\"
        ;;
    esac
  done
  chmod +x deploy/release.sh deploy/smoke.sh deploy/m5_gate.sh deploy/restore.sh deploy/backup.sh deploy/nginx/*.sh deploy/postgres/*.sh
"

log "4/5 transferring pre-built Docker image(s) over SSH: ${images_to_send[*]}"
docker save "${images_to_send[@]}" | gzip -1 | remote_ssh "set -euo pipefail
  gunzip -c | docker load
  docker image inspect $(printf '%q' "event-platform:$tag") >/dev/null
"

log "5/5 executing remote release.sh --no-build"
quoted_args=""
for a in "${release_args[@]}"; do
  quoted_args+=" $(printf '%q' "$a")"
done
remote_ssh "set -euo pipefail && cd ${remote_dir_q} && bash deploy/release.sh${quoted_args}"

if [ "$keep_images" -gt 0 ]; then
  prev_ref="${prev_image:-}"
  curr_ref="event-platform:$tag"
  extra_keep=$(( keep_images > 1 ? keep_images - 1 : 0 ))
  [ -n "$prev_ref" ] && [ "$prev_ref" != "$curr_ref" ] && extra_keep=$(( keep_images > 2 ? keep_images - 2 : 0 ))
  remote_ssh "set -euo pipefail
    old_imgs=\"\$(docker images event-platform --format '{{.Repository}}:{{.Tag}}' | grep -Fvx -e 'event-platform:<none>' -e 'event-platform:local' -e $(printf '%q' "$curr_ref") $( [ -n "$prev_ref" ] && printf '%s %q' '-e' "$prev_ref" ) | tail -n +$((extra_keep + 1)) || true)\"
    if [ -n \"\$old_imgs\" ]; then
      echo \"pruning older remote app images: \$old_imgs\"
      docker rmi \$old_imgs >/dev/null 2>&1 || true
    fi
  "
fi

log "remote deploy complete: event-platform:${tag} active on ${host}"
