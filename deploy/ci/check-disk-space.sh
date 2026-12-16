#!/usr/bin/env bash
# Pre-flight read-only disk space check for CI/CD runner workloads.
# Never deletes files, containers, images, or volumes.
set -euo pipefail

min_free_gb="${MIN_FREE_DISK_GB:-10}"
if [[ ! "$min_free_gb" =~ ^[1-9][0-9]*$ ]]; then
  echo "::error::MIN_FREE_DISK_GB must be a positive integer (got: '$min_free_gb')" >&2
  exit 1
fi

default_warn_gb=$((min_free_gb + 5))
warn_free_gb="${WARN_FREE_DISK_GB:-$default_warn_gb}"
if [[ ! "$warn_free_gb" =~ ^[0-9]+$ ]]; then
  echo "::error::WARN_FREE_DISK_GB must be a non-negative integer (got: '$warn_free_gb')" >&2
  exit 1
fi

check_docker_root="${CHECK_DOCKER_ROOT:-false}"
case "$check_docker_root" in
  true|false) ;;
  *)
    echo "::error::CHECK_DOCKER_ROOT must be 'true' or 'false' (got: '$check_docker_root')" >&2
    exit 1
    ;;
esac

candidates=()
if [ -n "${GITHUB_WORKSPACE:-}" ] && [ -d "${GITHUB_WORKSPACE}" ]; then
  candidates+=("${GITHUB_WORKSPACE}")
else
  candidates+=("${PWD}")
fi

if [ -n "${RUNNER_TEMP:-}" ] && [ -d "${RUNNER_TEMP}" ]; then
  candidates+=("${RUNNER_TEMP}")
elif [ -d "/tmp" ]; then
  candidates+=("/tmp")
fi

if [ "$check_docker_root" = "true" ] && command -v docker >/dev/null 2>&1; then
  docker_root="$(docker info --format '{{.DockerRootDir}}' 2>/dev/null || true)"
  if [ -n "$docker_root" ] && [ -d "$docker_root" ]; then
    candidates+=("$docker_root")
  fi
fi

min_kb=$((min_free_gb * 1048576))
warn_kb=$((warn_free_gb * 1048576))

declare -A seen_mounts=()
failed=0

for path in "${candidates[@]}"; do
  df_line="$(df -Pk "$path" | awk 'NR==2 {avail=$4; $1=$2=$3=$4=$5=""; sub(/^[ \t]+/, ""); print avail "\t" $0}')"
  avail_kb="${df_line%%$'\t'*}"
  mount_point="${df_line#*$'\t'}"

  [ -n "$avail_kb" ] && [ -n "$mount_point" ] || {
    echo "::error::Unable to parse free disk space for path '$path'" >&2
    exit 1
  }

  if [ -n "${seen_mounts[$mount_point]+x}" ]; then
    continue
  fi
  seen_mounts["$mount_point"]=1

  avail_gib="$(awk -v kb="$avail_kb" 'BEGIN { printf "%.2f", kb / 1048576 }')"
  echo "Disk check: mount='${mount_point}' path='${path}' available=${avail_gib} GiB (warn<${warn_free_gb} GiB, min>=${min_free_gb} GiB)"

  if [ "$avail_kb" -lt "$min_kb" ]; then
    echo "::error::Insufficient free disk space on '${mount_point}' (checked '${path}'): ${avail_gib} GiB available, minimum required is ${min_free_gb} GiB." >&2
    failed=1
  elif [ "$avail_kb" -lt "$warn_kb" ]; then
    echo "::warning::Low free disk space on '${mount_point}' (checked '${path}'): ${avail_gib} GiB available (warning threshold < ${warn_free_gb} GiB)."
  fi
done

if [ "$failed" -ne 0 ]; then
  exit 1
fi
