#!/usr/bin/env bash
# Unified deployment execution script invoked by reusable-deploy.yml on the target
# self-hosted runner (`dev` or `production`). Acquires a per-environment deployment
# lock (flock) inside DEPLOY_DIR/.deploy-state so Dev and Production remain isolated.
set -euo pipefail

resolve_path() {
  local raw="$1" base="$2"
  case "$raw" in
    *..*) echo "::error::Path must not contain '..': $raw" >&2; return 1 ;;
    /*) printf '%s' "$raw" ;;
    "~") printf '%s' "$HOME" ;;
    "~/"*) printf '%s' "${HOME}/${raw#~/}" ;;
    *) printf '%s' "${base}/${raw}" ;;
  esac
}

json_get() {
  local file="$1" key="$2"
  if command -v jq >/dev/null 2>&1; then
    jq -r --arg k "$key" '.[$k] // "" | if type == "string" then . else "" end' "$file"
  else
    python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); v=d.get(sys.argv[2],""); print(v if isinstance(v,str) else "")' "$file" "$key"
  fi
}

calc_sha256_file() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  else
    shasum -a 256 "$1" | awk '{print $1}'
  fi
}

split_csv() {
  local raw="$1"
  local -n out_arr="$2"
  out_arr=()
  local IFS=','
  local item
  read -ra items <<< "$raw"
  for item in "${items[@]}"; do
    item="${item#"${item%%[![:space:]]*}"}"
    item="${item%"${item##*[![:space:]]}"}"
    [ -n "$item" ] && out_arr+=("$item")
  done
}

sync_dev_deploy_assets() {
  local src_deploy="${GITHUB_WORKSPACE}/deploy"
  local dst_deploy="${DEPLOY_DIR_ABS}/deploy"
  mkdir -p "$dst_deploy" "$dst_deploy/postgres" "$dst_deploy/nginx"

  for rel in \
    docker-compose.dev.yml \
    docker-compose.dev.secrets.example.yml \
    smoke.sh \
    backup.sh \
    backup-app.sh \
    restore.sh \
    m5_gate.sh \
    provision-dev-account.sh
  do
    if [ -f "${src_deploy}/${rel}" ]; then
      cp -f "${src_deploy}/${rel}" "${dst_deploy}/${rel}"
      sed -i 's/\r$//' "${dst_deploy}/${rel}" 2>/dev/null || true
    fi
  done
  chmod +x "$dst_deploy"/*.sh 2>/dev/null || true

  cp -Rf "${src_deploy}/postgres/." "${dst_deploy}/postgres/"
  cp -Rf "${src_deploy}/nginx/." "${dst_deploy}/nginx/"
  chmod +x "${dst_deploy}/postgres"/*.sh "${dst_deploy}/nginx"/*.sh 2>/dev/null || true
}

run_compose() {
  docker compose "${BASE_COMPOSE_ARGS[@]}" "$@"
}

psql_owner() {
  run_compose run -T --rm --no-deps --entrypoint psql db-grants -X -v ON_ERROR_STOP=1 "$@"
}

cleanup_docker_config() {
  local cfg="${DEPLOY_DOCKER_CONFIG_TMP:-}"
  case "$cfg" in
    "${RUNNER_TEMP:-/tmp}"/deploy-docker-config.*)
      if [ -d "$cfg" ]; then
        docker --config "$cfg" logout >/dev/null 2>&1 || true
        rm -rf "$cfg"
      fi
      ;;
    "") ;;
    *) echo "::warning::Refusing to delete unexpected docker config path: $cfg" ;;
  esac
}

main() {
  echo "::group::Validate deployment environment"
  IMAGE_REPOSITORY="${IMAGE_REPOSITORY:-}"
  : "${ENVIRONMENT:?}" "${COMPOSE_PROJECT_NAME:?}" "${DEPLOY_DIR:?}" "${IMAGE_REPOSITORY:?}"
  : "${SHA:?}" "${TAG:?}" "${IMAGE_DIGEST:?}" "${DEPLOYABLE_HASH:?}"
  : "${IS_ROLLBACK:?}" "${MAINTENANCE:?}" "${FORCE:?}" "${UPDATE_NGINX:?}"
  UPDATE_POSTGRES="${UPDATE_POSTGRES:-false}"

  [[ "$IMAGE_REPOSITORY" == "${IMAGE_REPOSITORY,,}" ]] || { echo "::error::IMAGE_REPOSITORY must be lowercase: $IMAGE_REPOSITORY" >&2; exit 1; }
  [[ "$IMAGE_REPOSITORY" =~ ^[a-z0-9._-]+(/[a-z0-9._-]+)+$ ]] || { echo "::error::Invalid IMAGE_REPOSITORY format: $IMAGE_REPOSITORY" >&2; exit 1; }

  [[ "$SHA" =~ ^[0-9a-f]{40}$ ]] || { echo "::error::Invalid target SHA: $SHA" >&2; exit 1; }
  EXPECTED_IMAGE_REVISION="${EXPECTED_IMAGE_REVISION:-$SHA}"
  [[ "$EXPECTED_IMAGE_REVISION" =~ ^[0-9a-f]{40}$ ]] || {
    echo "::error::Invalid EXPECTED_IMAGE_REVISION: '$EXPECTED_IMAGE_REVISION'" >&2
    exit 1
  }
  if [ "$ENVIRONMENT" = "dev" ]; then
    [[ "$TAG" =~ ^dev-[0-9a-f]{12}$ ]] || { echo "::error::Invalid dev image tag (expected dev-<sha12>): $TAG" >&2; exit 1; }
  else
    [[ "$TAG" =~ ^[0-9a-f]{12}$ ]] || { echo "::error::Invalid image tag (expected <sha12>): $TAG" >&2; exit 1; }
  fi
  [[ "$IMAGE_DIGEST" =~ ^sha256:[0-9a-f]{64}$ ]] || { echo "::error::Invalid image digest: $IMAGE_DIGEST" >&2; exit 1; }
  [[ "$DEPLOYABLE_HASH" =~ ^[0-9a-f]{64}$ ]] || { echo "::error::Invalid deployable_hash: $DEPLOYABLE_HASH" >&2; exit 1; }
  IMAGE_REF="${IMAGE_REF:-${IMAGE_REPOSITORY}:${TAG}@${IMAGE_DIGEST}}"
  : "${IMAGE_REF:?}"
  case "$MAINTENANCE" in true|false) ;; *) echo "::error::Invalid maintenance flag: $MAINTENANCE" >&2; exit 1 ;; esac
  case "$FORCE" in true|false) ;; *) echo "::error::Invalid force flag: $FORCE" >&2; exit 1 ;; esac
  case "$IS_ROLLBACK" in true|false) ;; *) echo "::error::Invalid is_rollback flag: $IS_ROLLBACK" >&2; exit 1 ;; esac
  case "$UPDATE_NGINX" in true|false) ;; *) echo "::error::Invalid update_nginx flag: $UPDATE_NGINX" >&2; exit 1 ;; esac
  case "$UPDATE_POSTGRES" in true|false) ;; *) echo "::error::Invalid update_postgres flag: $UPDATE_POSTGRES" >&2; exit 1 ;; esac

  for cmd in docker curl bash git flock; do
    command -v "$cmd" >/dev/null 2>&1 || { echo "::error::Required command missing on runner: $cmd" >&2; exit 1; }
  done
  command -v jq >/dev/null 2>&1 || command -v python3 >/dev/null 2>&1 || {
    echo "::error::Either jq or python3 is required on the runner" >&2
    exit 1
  }
  command -v sha256sum >/dev/null 2>&1 || command -v shasum >/dev/null 2>&1 || {
    echo "::error::Either sha256sum or shasum is required on the runner" >&2
    exit 1
  }
  docker info >/dev/null 2>&1 || { echo "::error::Docker Engine is unavailable or runner lacks socket permission" >&2; exit 1; }
  docker compose version >/dev/null 2>&1 || { echo "::error::Docker Compose v2 is unavailable" >&2; exit 1; }

  deploy_dir="$(resolve_path "$DEPLOY_DIR" "$HOME")"
  [ -d "$deploy_dir" ] || { echo "::error::DEPLOY_DIR does not exist: $deploy_dir" >&2; exit 1; }
  DEPLOY_DIR_ABS="$(cd "$deploy_dir" && pwd -P)"
  ws_abs="$(cd "$GITHUB_WORKSPACE" && pwd -P)"
  case "$DEPLOY_DIR_ABS" in
    "$ws_abs"|"$ws_abs"/*)
      echo "::error::DEPLOY_DIR ($DEPLOY_DIR_ABS) must be outside GITHUB_WORKSPACE ($ws_abs)" >&2
      exit 1
      ;;
  esac

  if [ "$ENVIRONMENT" = "dev" ]; then
    sync_dev_deploy_assets
  fi

  compose_files_raw="${DEPLOY_COMPOSE_FILES:-${DEPLOY_COMPOSE_FILE:-docker-compose.local.yml}}"
  split_csv "$compose_files_raw" raw_compose_list
  [ "${#raw_compose_list[@]}" -gt 0 ] || { echo "::error::No Compose files configured" >&2; exit 1; }

  if [ -n "${DEPLOY_STATE_FILE:-}" ]; then
    STATE_FILE="$(resolve_path "$DEPLOY_STATE_FILE" "$DEPLOY_DIR_ABS")"
  else
    STATE_FILE="${DEPLOY_DIR_ABS}/.deploy-state/${ENVIRONMENT}.json"
  fi
  case "$STATE_FILE" in
    "$ws_abs"|"$ws_abs"/*)
      echo "::error::DEPLOY_STATE_FILE ($STATE_FILE) must be outside GITHUB_WORKSPACE ($ws_abs)" >&2
      exit 1
      ;;
  esac

  CURRENT_RECORDED_SHA=""
  CURRENT_RECORDED_IMAGE_REF=""
  PREV_RECORDED_IMAGE_REF=""
  if [ -f "$STATE_FILE" ]; then
    CURRENT_RECORDED_SHA="$(json_get "$STATE_FILE" "commit_sha" 2>/dev/null || true)"
    CURRENT_RECORDED_IMAGE_REF="$(json_get "$STATE_FILE" "image_ref" 2>/dev/null || true)"
    PREV_RECORDED_IMAGE_REF="$(json_get "$STATE_FILE" "previous_image_ref" 2>/dev/null || true)"
  fi

  if [ "$ENVIRONMENT" = "dev" ]; then
    bash "${GITHUB_WORKSPACE}/deploy/ci/render-dev-secrets.sh" "$DEPLOY_DIR_ABS" "$CURRENT_RECORDED_IMAGE_REF"
  fi

  COMPOSE_PATHS=()
  for cf in "${raw_compose_list[@]}"; do
    cpath="$(resolve_path "$cf" "$DEPLOY_DIR_ABS")"
    [ -f "$cpath" ] || { echo "::error::Compose file not found: $cpath" >&2; exit 1; }
    cdir="$(cd "$(dirname "$cpath")" && pwd -P)"
    case "$cdir" in
      "$DEPLOY_DIR_ABS"|"$DEPLOY_DIR_ABS"/*) ;;
      *) echo "::error::Compose file ($cpath) must reside inside DEPLOY_DIR ($DEPLOY_DIR_ABS)" >&2; exit 1 ;;
    esac
    COMPOSE_PATHS+=("$cpath")
  done

  ENV_FILE_PATH=""
  if [ -n "${DEPLOY_ENV_FILE:-}" ]; then
    ENV_FILE_PATH="$(resolve_path "$DEPLOY_ENV_FILE" "$DEPLOY_DIR_ABS")"
    [ -f "$ENV_FILE_PATH" ] || { echo "::error::Configured DEPLOY_ENV_FILE not found: $ENV_FILE_PATH" >&2; exit 1; }
  fi

  export IMAGE_TAG="${TAG}@${IMAGE_DIGEST}"
  export APP_IMAGE="${IMAGE_REF}"
  export COMPOSE_PROJECT_NAME

  BASE_COMPOSE_ARGS=(--project-directory "$DEPLOY_DIR_ABS" -p "$COMPOSE_PROJECT_NAME")
  for cp in "${COMPOSE_PATHS[@]}"; do
    BASE_COMPOSE_ARGS+=(-f "$cp")
  done
  [ -n "$ENV_FILE_PATH" ] && BASE_COMPOSE_ARGS+=(--env-file "$ENV_FILE_PATH")

  default_services="$(run_compose config --services)"
  has_default_minio=false
  if printf '%s\n' "$default_services" | grep -qx 'minio'; then
    has_default_minio=true
  fi
  storage_provider="${DEPLOY_STORAGE_PROVIDER:-}"
  if [ -z "$storage_provider" ] && [ -n "$ENV_FILE_PATH" ]; then
    storage_provider="$(sed -n 's/^STORAGE_PROVIDER=//p' "$ENV_FILE_PATH" | tail -n1 | tr -d '\r' | sed 's/[[:space:]]*#.*$//;s/[[:space:]]*$//;s/^["'"'"']//;s/["'"'"']$//')"
  fi
  if [ -z "$storage_provider" ]; then
    if [ "$has_default_minio" = "true" ]; then
      storage_provider="minio"
    else
      storage_provider="s3"
    fi
  fi
  case "$storage_provider" in
    s3|minio) ;;
    *) echo "::error::Invalid storage provider '$storage_provider' (expected s3 or minio)" >&2; exit 1 ;;
  esac

  USE_MINIO_PROFILE=false
  if [ "$storage_provider" = "minio" ] && [ "$has_default_minio" != "true" ]; then
    USE_MINIO_PROFILE=true
    BASE_COMPOSE_ARGS+=(--profile minio)
  fi

  if [ "$ENVIRONMENT" = "dev" ] && [ -z "${DEPLOY_BASE_URL:-}" ]; then
    echo "::error::DEPLOY_BASE_URL must be configured for dev deployments (refusing localhost:443 fallback)" >&2
    exit 1
  fi
  if [ -n "${DEPLOY_BASE_URL:-}" ]; then
    if [[ ! "$DEPLOY_BASE_URL" =~ ^https?://[A-Za-z0-9._:-]+$ ]]; then
      echo "::error::Invalid DEPLOY_BASE_URL format: '$DEPLOY_BASE_URL'" >&2
      exit 1
    fi
  fi

  KEEP_IMAGES="${DEPLOY_KEEP_IMAGES:-3}"
  if [[ ! "$KEEP_IMAGES" =~ ^[0-9]+$ ]] || [ "$KEEP_IMAGES" -lt 3 ]; then
    echo "::warning::DEPLOY_KEEP_IMAGES='$KEEP_IMAGES' is below minimum 3; enforcing 3 retained images."
    KEEP_IMAGES=3
  fi

  BACKUP_DIR="${DEPLOY_DIR_ABS}/deploy/backups"
  M5_DIR="${DEPLOY_DIR_ABS}/deploy/artifacts/m5"
  STOP_TIMEOUT=45
  DRAIN_WAIT_SECS=5

  if [ -z "$CURRENT_RECORDED_IMAGE_REF" ]; then
    api_cid="$(docker ps -q \
      --filter "label=com.docker.compose.project=${COMPOSE_PROJECT_NAME}" \
      --filter "label=com.docker.compose.service=api" | head -n1 || true)"
    if [ -n "$api_cid" ]; then
      CURRENT_RECORDED_IMAGE_REF="$(docker inspect --format '{{.Config.Image}}' "$api_cid" 2>/dev/null || true)"
    fi
  fi

  if [ "$IS_ROLLBACK" != "true" ] && [ "$FORCE" != "true" ] \
     && [[ "$CURRENT_RECORDED_SHA" =~ ^[0-9a-f]{40}$ ]] \
     && [ "$CURRENT_RECORDED_SHA" != "$SHA" ] \
     && [ "$CURRENT_RECORDED_SHA" != "${PLAN_LAST_SHA:-}" ] \
     && git cat-file -e "${CURRENT_RECORDED_SHA}^{commit}" 2>/dev/null \
     && git merge-base --is-ancestor "$SHA" "$CURRENT_RECORDED_SHA" 2>/dev/null; then
    echo "::error::Deployment state advanced to newer commit $CURRENT_RECORDED_SHA while queued; refusing to overwrite with $SHA." >&2
    exit 1
  fi

  echo "Validated $ENVIRONMENT deploy: project=$COMPOSE_PROJECT_NAME dir=$DEPLOY_DIR_ABS files=${COMPOSE_PATHS[*]} storage=$storage_provider"
  echo "::endgroup::"

  trap cleanup_docker_config EXIT

  REGISTRY_HOST="${REGISTRY:-}"
  if [ -z "$REGISTRY_HOST" ]; then
    first_seg="${IMAGE_REPOSITORY%%/*}"
    if [[ "$first_seg" == *.* ]] || [[ "$first_seg" == *:* ]] || [ "$first_seg" = "localhost" ]; then
      REGISTRY_HOST="$first_seg"
    fi
  fi

  pull_user="${REGISTRY_PULL_USERNAME:-}"
  pull_token="${REGISTRY_PULL_TOKEN:-}"
  if [ -n "$pull_user" ] && [ -n "$pull_token" ]; then
    echo "::group::Authenticate to container registry (${REGISTRY_HOST:-default})"
    # Script-owned config dir: cleanup deletes only this path, never an ambient DOCKER_CONFIG
    # that the runner service may export for the deploy user.
    docker_cfg="$(mktemp -d "${RUNNER_TEMP:-/tmp}/deploy-docker-config.XXXXXX")"
    chmod 700 "$docker_cfg"
    DEPLOY_DOCKER_CONFIG_TMP="$docker_cfg"
    if [ -n "$REGISTRY_HOST" ]; then
      printf '%s\n' "$pull_token" \
        | docker --config "$docker_cfg" login "$REGISTRY_HOST" --username "$pull_user" --password-stdin >/dev/null
    else
      printf '%s\n' "$pull_token" \
        | docker --config "$docker_cfg" login --username "$pull_user" --password-stdin >/dev/null
    fi
    export DOCKER_CONFIG="$docker_cfg"
    echo "Authenticated to ${REGISTRY_HOST:-registry} with read-only pull credential ($pull_user)."
    echo "::endgroup::"
  elif [ -n "$pull_user" ] || [ -n "$pull_token" ]; then
    echo "::error::Both REGISTRY_PULL_USERNAME and REGISTRY_PULL_TOKEN must be set together." >&2
    exit 1
  fi

  # Acquire per-environment deployment lock inside DEPLOY_DIR/.deploy-state (pull -> cleanup).
  state_dir="$(dirname "$STATE_FILE")"
  mkdir -p "$state_dir"
  chmod 700 "$state_dir"
  lock_file="${DEPLOY_LOCK_FILE:-${state_dir}/.deploy.lock}"
  lock_timeout="${DEPLOY_LOCK_TIMEOUT_SECS:-900}"
  (
    umask 077
    : >> "$lock_file"
  )
  chmod 600 "$lock_file" 2>/dev/null || true
  echo "Waiting for environment deployment lock ($lock_file, timeout=${lock_timeout}s)..."
  exec 9<"$lock_file"
  flock -w "$lock_timeout" 9 || {
    echo "::error::Timed out waiting for environment deployment lock $lock_file" >&2
    exit 1
  }
  echo "Acquired environment deployment lock."

  echo "::group::Pull and verify application image"
  pull_ref="${IMAGE_REPOSITORY}@${IMAGE_DIGEST}"
  docker pull --quiet "$pull_ref"

  repo_digests="$(docker image inspect "$pull_ref" --format '{{json .RepoDigests}}')"
  echo "$repo_digests" | grep -Fq "${IMAGE_REPOSITORY}@${IMAGE_DIGEST}" || {
    echo "::error::Pulled image digest verification failed: expected ${IMAGE_REPOSITORY}@${IMAGE_DIGEST}, got $repo_digests" >&2
    exit 1
  }

  img_rev="$(docker image inspect "$pull_ref" --format '{{index .Config.Labels "org.opencontainers.image.revision"}}' 2>/dev/null || true)"
  img_tree="$(docker image inspect "$pull_ref" --format '{{index .Config.Labels "dev.fcajdn.deployable-hash"}}' 2>/dev/null || true)"

  if [ "$img_tree" != "$DEPLOYABLE_HASH" ]; then
    echo "::error::Pulled image deployable-hash '$img_tree' does not match target '$DEPLOYABLE_HASH'" >&2
    exit 1
  fi
  if [ "$img_rev" != "$EXPECTED_IMAGE_REVISION" ]; then
    echo "::error::Pulled image revision label '$img_rev' does not match expected revision '$EXPECTED_IMAGE_REVISION'" >&2
    exit 1
  fi

  docker tag "$pull_ref" "${IMAGE_REPOSITORY}:${TAG}"

  cfg_json="$(run_compose --profile tools config --format json)"
  check_service_image() {
    local svc="$1" got
    if command -v jq >/dev/null 2>&1; then
      got="$(printf '%s' "$cfg_json" | jq -r --arg s "$svc" '.services[$s].image // ""')"
    else
      got="$(printf '%s' "$cfg_json" | python3 -c 'import json,sys; d=json.load(sys.stdin); print(d.get("services",{}).get(sys.argv[1],{}).get("image",""))' "$svc")"
    fi
    [ -n "$got" ] || { echo "::error::Compose service '$svc' missing from Compose config" >&2; exit 1; }
    if [[ "$got" != "${IMAGE_REPOSITORY}"*"@${IMAGE_DIGEST}"* ]]; then
      echo "::error::Service '$svc' resolved to '$got' instead of '${IMAGE_REPOSITORY}...@${IMAGE_DIGEST}'" >&2
      exit 1
    fi
  }
  for svc in migrate doctor api worker scheduler; do
    check_service_image "$svc"
  done
  echo "Verified image $IMAGE_REF across all application services."
  echo "::endgroup::"

  echo "::group::Ensure infrastructure images and backing services"
  if command -v jq >/dev/null 2>&1; then
    pg_img="$(printf '%s' "$cfg_json" | jq -r '.services.postgres.image // "event-platform-postgres:1"')"
    proxy_img="$(printf '%s' "$cfg_json" | jq -r '.services.proxy.image // "event-platform-proxy:1"')"
  else
    pg_img="$(printf '%s' "$cfg_json" | python3 -c 'import json,sys; print(json.load(sys.stdin).get("services",{}).get("postgres",{}).get("image","event-platform-postgres:1"))')"
    proxy_img="$(printf '%s' "$cfg_json" | python3 -c 'import json,sys; print(json.load(sys.stdin).get("services",{}).get("proxy",{}).get("image","event-platform-proxy:1"))')"
  fi

  if [ -d "${GITHUB_WORKSPACE}/deploy/postgres" ]; then
    if ! docker image inspect "$pg_img" >/dev/null 2>&1 || { [ "$ENVIRONMENT" = "dev" ] && [ "$UPDATE_POSTGRES" = "true" ]; }; then
      echo "Building postgres infra image $pg_img from deploy/postgres"
      docker build -t "$pg_img" "${GITHUB_WORKSPACE}/deploy/postgres"
    fi
  fi
  if [ -d "${GITHUB_WORKSPACE}/deploy/nginx" ]; then
    if ! docker image inspect "$proxy_img" >/dev/null 2>&1 || [ "$UPDATE_NGINX" = "true" ]; then
      echo "Building proxy infra image $proxy_img from deploy/nginx"
      docker build -t "$proxy_img" "${GITHUB_WORKSPACE}/deploy/nginx"
    fi
  fi

  pg_running="$(run_compose ps -q --status running postgres 2>/dev/null | head -n1 || true)"
  if [ -z "$pg_running" ]; then
    run_compose up -d --no-deps --no-build --wait postgres
  fi
  if printf '%s\n' "$default_services" | grep -qx 'mailpit'; then
    mailpit_running="$(run_compose ps -q --status running mailpit 2>/dev/null | head -n1 || true)"
    if [ -z "$mailpit_running" ]; then
      run_compose up -d --no-deps --no-build --wait mailpit
    fi
  fi
  if [ "$storage_provider" = "minio" ]; then
    minio_running="$(run_compose ps -q --status running minio 2>/dev/null | head -n1 || true)"
    if [ -z "$minio_running" ]; then
      run_compose up -d --no-deps --no-build --wait minio
    fi
    if [ -z "$(run_compose ps -a -q minio-init 2>/dev/null | head -n1 || true)" ]; then
      run_compose run --rm --no-deps minio-init
    fi
  fi
  # Run on every deploy, not only when no proxy-certs container exists: an exited one-shot from an
  # earlier `up` would otherwise skip renewal forever. The script is idempotent (reuses a valid pair).
  PROXY_CERTS_REGENERATED="false"
  certs_out="$(run_compose run --rm --no-deps proxy-certs 2>&1)" \
    || { printf '%s\n' "$certs_out"; exit 1; }
  printf '%s\n' "$certs_out"
  if printf '%s' "$certs_out" | grep -q 'generated a '; then
    # New CA + leaf on disk. Running proxies keep serving the old leaf from memory, which still matches
    # the CA the running app processes trust. They are recreated below after api/worker/scheduler
    # have been recreated with the new CA, so an earlier failure never leaves mismatched CAs.
    echo "::warning::proxy certificate regenerated; proxies will be recreated after the app services"
    PROXY_CERTS_REGENERATED="true"
  fi
  echo "::endgroup::"

  echo "::group::Check pending migrations"
  events_exists="$(psql_owner -tAc "SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_schema = 'public' AND table_name = 'events')" | tr -d '[:space:]')"
  migrations_exists="$(psql_owner -tAc "SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_schema = 'public' AND table_name = 'seaql_migrations')" | tr -d '[:space:]')"

  pending_non_compat=""
  m5_pending="f"
  if [ "$events_exists" = "t" ]; then
    if [ "$migrations_exists" != "t" ]; then
      pending_non_compat="m20261301_000001_event_participations,m20261302_000001_backfill_speakers,m20261303_000001_transition_user_roles,m20261305_000001_contract_legacy_speaker,m20261401_000001_attendee_applications,m20261402_000001_attendee_notification_types,m20261120_123145_curated_registration_phase1,m20261122_141653_curated_registration_phase2_contract"
      m5_pending="t"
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
      [ "$m5_applied" != "t" ] && m5_pending="t"
    fi
  fi

  if [ "$MAINTENANCE" != "true" ] && [ -n "$pending_non_compat" ]; then
    echo "::error::FAILED CLOSED: non-backward-compatible migration(s) pending ($pending_non_compat) on an existing database. Re-run via workflow_dispatch with maintenance=true." >&2
    exit 1
  fi

  if [ "$IS_ROLLBACK" = "true" ] && [ "$migrations_exists" = "t" ]; then
    target_migs="$(git ls-tree --name-only "$SHA" -- migration/src/ | sed -n 's#^migration/src/\(.*\)\.rs$#\1#p' | grep -vx 'lib' || true)"
    applied_migs="$(psql_owner -tAc "SELECT version FROM public.seaql_migrations ORDER BY version")"
    incompatible_applied=""
    additive_ahead=""
    while IFS= read -r ver; do
      [ -n "$ver" ] || continue
      if ! printf '%s\n' "$target_migs" | grep -qx "$ver"; then
        case "$ver" in
          m20261301_000001_event_participations|m20261302_000001_backfill_speakers|m20261303_000001_transition_user_roles|m20261305_000001_contract_legacy_speaker|m20261401_000001_attendee_applications|m20261402_000001_attendee_notification_types|m20261501_000001_account_verification_and_ownership|m20261502_000001_user_avatars|m20261120_123145_curated_registration_phase1|m20261122_141653_curated_registration_phase2_contract)
            incompatible_applied="${incompatible_applied:+${incompatible_applied},}${ver}"
            ;;
          *)
            additive_ahead="${additive_ahead:+${additive_ahead},}${ver}"
            ;;
        esac
      fi
    done <<< "$applied_migs"

    if [ -n "$incompatible_applied" ]; then
      echo "::error::Rollback blocked: incompatible migration(s) already applied ($incompatible_applied) absent from target $TAG. Restore a pre-migration backup first." >&2
      exit 1
    fi
    if [ -n "$additive_ahead" ]; then
      echo "::warning::Target commit $TAG predates applied migration(s): $additive_ahead. Schema remains forward-only."
    fi
  fi
  echo "Migration check passed (events_exists=$events_exists, m5_pending=$m5_pending, maintenance=$MAINTENANCE)."
  echo "::endgroup::"

  echo "::group::Maintenance mode and backup"
  if [ "$MAINTENANCE" = "true" ]; then
    echo "Stopping api, worker, and scheduler cleanly (timeout=${STOP_TIMEOUT}s)"
    run_compose stop -t "$STOP_TIMEOUT" api worker scheduler
    run_compose rm -sf api worker scheduler >/dev/null 2>&1 || true

    running_apps="$(run_compose ps -q --status running api worker scheduler 2>/dev/null || true)"
    if [ -n "$running_apps" ]; then
      echo "::error::maintenance FAILED CLOSED: api/worker/scheduler remain running before migrate: $running_apps" >&2
      exit 1
    fi

    active_app_conns=0
    attempt=0
    while [ "$attempt" -le "$DRAIN_WAIT_SECS" ]; do
      active_app_conns="$(psql_owner -tAc "SELECT count(*)::bigint FROM pg_stat_activity WHERE datname = current_database() AND pid <> pg_backend_pid() AND usename IN ('app_runtime', 'app_queue')" | tr -d '[:space:]')"
      [ "$active_app_conns" = "0" ] && break
      attempt=$((attempt + 1))
      [ "$attempt" -le "$DRAIN_WAIT_SECS" ] && sleep 1
    done
    if [ "$active_app_conns" != "0" ]; then
      echo "::error::maintenance FAILED CLOSED: $active_app_conns app_runtime/app_queue session(s) still connected" >&2
      exit 1
    fi
    echo "Maintenance drain verified (0 active app_runtime/app_queue sessions)."
  fi

  PRE_RELEASE_BACKUP_SHA=""
  PRE_RELEASE_BACKUP_SIZE=""
  PRE_RELEASE_BACKUP_AT=""
  # Back up by default: an online deploy can still run migrations. Set BACKUP_BEFORE_DEPLOY=false
  # to skip on non-maintenance deployments (maintenance deployments always back up).
  if [ "$events_exists" = "t" ] && { [ "$MAINTENANCE" = "true" ] || [ "${BACKUP_BEFORE_DEPLOY:-true}" != "false" ]; }; then
    (
      umask 077
      mkdir -p "$BACKUP_DIR"
      backup_ts="$(date -u +%Y%m%dT%H%M%SZ)"
      backup_file="${BACKUP_DIR}/pre-migrate-${backup_ts}-${TAG}.dump"
      tmp_backup="${backup_file}.tmp"
      trap 'rm -f "$tmp_backup"' EXIT

      echo "Creating pre-migration pg_dump backup -> $backup_file"
      run_compose run -T --rm --no-deps --entrypoint pg_dump db-grants \
        -Fc --no-owner --no-acl > "$tmp_backup"
      [ -s "$tmp_backup" ] || { echo "::error::Pre-migration pg_dump produced empty file" >&2; exit 1; }

      run_compose run -T --rm --no-deps --entrypoint pg_restore db-grants \
        -l < "$tmp_backup" > "${backup_file}.toc"
      grep -q 'TABLE public events' "${backup_file}.toc" || {
        echo "::error::Pre-migration pg_dump TOC missing 'TABLE public events'" >&2
        exit 1
      }

      mv -f "$tmp_backup" "$backup_file"
      backup_sha="$(calc_sha256_file "$backup_file")"
      printf '%s  %s\n' "$backup_sha" "$(basename "$backup_file")" > "${backup_file}.sha256"
      echo "$backup_sha|$(wc -c < "$backup_file" | tr -d ' ')|$(date -u +%Y-%m-%dT%H:%M:%SZ)" > "${BACKUP_DIR}/.backup-meta-${TAG}.tmp"
    )
    meta_file="${BACKUP_DIR}/.backup-meta-${TAG}.tmp"
    IFS='|' read -r PRE_RELEASE_BACKUP_SHA PRE_RELEASE_BACKUP_SIZE PRE_RELEASE_BACKUP_AT < "$meta_file"
    rm -f "$meta_file"
    echo "Verified pre-migration backup (sha256=$PRE_RELEASE_BACKUP_SHA, size=$PRE_RELEASE_BACKUP_SIZE)"
  fi

  if [ "${M5_GATE_MODE:-auto}" = "always" ] || [ "$m5_pending" = "t" ]; then
    echo "Running pre-migrate M5 gate ($M5_DIR)"
    m5_compose_joined="$(IFS=','; echo "${COMPOSE_PATHS[*]}")"
    gate_args=(verify --m5-dir "$M5_DIR" --project-directory "$DEPLOY_DIR_ABS" --project-name "$COMPOSE_PROJECT_NAME" --compose-file "$m5_compose_joined" --env-file "${ENV_FILE_PATH:-}")
    [ "$storage_provider" = "minio" ] && [ "$USE_MINIO_PROFILE" = "true" ] && gate_args+=(--minio)
    (cd "$DEPLOY_DIR_ABS" && bash "${GITHUB_WORKSPACE}/deploy/m5_gate.sh" "${gate_args[@]}")
  fi
  echo "::endgroup::"

  echo "::group::Migrate, harden grants, and run doctor"
  run_compose run --rm --no-deps --pull never migrate

  has_queue_table="$(psql_owner -tAc "SELECT 1 FROM pg_tables WHERE schemaname = 'loco_queue' AND tablename = 'pg_loco_queue'" | tr -d '[:space:]')"
  if [ "$has_queue_table" != "1" ]; then
    echo "Cold database detected; bootstrapping loco_queue.pg_loco_queue via worker"
    run_compose up -d --no-deps --no-build worker
    for _ in $(seq 1 15); do
      if psql_owner -tAc "SELECT 1 FROM pg_tables WHERE schemaname = 'loco_queue' AND tablename = 'pg_loco_queue'" | grep -q 1; then
        break
      fi
      sleep 1
    done
    psql_owner -tAc "SELECT 1 FROM pg_tables WHERE schemaname = 'loco_queue' AND tablename = 'pg_loco_queue'" | grep -q 1 || {
      echo "::error::Failed to initialize loco_queue.pg_loco_queue" >&2
      exit 1
    }
    if [ "$MAINTENANCE" = "true" ]; then
      run_compose stop -t "$STOP_TIMEOUT" worker
    fi
  fi

  run_compose run --rm --no-deps db-grants
  if [ -f "${GITHUB_WORKSPACE}/deploy/postgres/harden.sql" ]; then
    psql_owner < "${GITHUB_WORKSPACE}/deploy/postgres/harden.sql"
  fi

  if [ -n "$PRE_RELEASE_BACKUP_SHA" ]; then
    has_backup_runs="$(psql_owner -tAc "SELECT to_regclass('public.backup_runs') IS NOT NULL" | tr -d '[:space:]')"
    if [ "$has_backup_runs" = "t" ]; then
      psql_owner -v ON_ERROR_STOP=1 \
        -v ts="$PRE_RELEASE_BACKUP_AT" \
        -v sz="$PRE_RELEASE_BACKUP_SIZE" \
        -v sha="$PRE_RELEASE_BACKUP_SHA" <<'SQL'
INSERT INTO public.backup_runs (backup_kind, completed_at, size_bytes, sha256, toc_verified)
VALUES ('pre_release', (:'ts')::timestamptz, (:'sz')::bigint, :'sha', true);
DELETE FROM public.backup_runs WHERE completed_at < now() - interval '365 days';
SQL
    fi
  fi

  run_compose --profile tools run --rm --no-deps --pull never doctor
  echo "::endgroup::"

  echo "::group::Roll out worker, scheduler, api, and proxy"
  run_compose up -d --no-deps --no-build --force-recreate worker scheduler
  if [ "$storage_provider" = "s3" ] && [ "$has_default_minio" != "true" ]; then
    run_compose --profile minio rm -sf minio minio-init minio-proxy >/dev/null 2>&1 || true
  fi
  for svc in worker scheduler; do
    cid="$(run_compose ps -q --status running "$svc" | head -n1 || true)"
    [ -n "$cid" ] || { echo "::error::Service '$svc' failed to reach running state" >&2; exit 1; }
  done

  run_compose up -d --no-deps --no-build --force-recreate --wait api

  tickets_table_exists="$(psql_owner -tAc "SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_schema = 'public' AND table_name = 'event_tickets')" | tr -d '[:space:]')"
  if [ "$tickets_table_exists" = "t" ]; then
    echo "Backfilling eligible event tickets (idempotent)"
    run_compose exec -T api ./event_platform-cli task backfill_event_tickets
  fi

  proxies=(proxy)
  if printf '%s\n' "$default_services" | grep -qx 'minio-proxy' || [ "$USE_MINIO_PROFILE" = "true" ]; then
    proxies+=(minio-proxy)
  fi

  proxy_running="$(run_compose ps -q --status running proxy 2>/dev/null | head -n1 || true)"
  if [ "$UPDATE_NGINX" = "true" ] || [ "${PROXY_CERTS_REGENERATED:-false}" = "true" ] || [ -z "$proxy_running" ]; then
    run_compose up -d --no-deps --no-build --force-recreate --wait "${proxies[@]}"
  else
    for p in "${proxies[@]}"; do
      p_running="$(run_compose ps -q --status running "$p" 2>/dev/null | head -n1 || true)"
      if [ -z "$p_running" ]; then
        run_compose up -d --no-deps --no-build --wait "$p"
      fi
    done
  fi
  for p in "${proxies[@]}"; do
    run_compose exec -T "$p" nginx -s reload
  done
  echo "::endgroup::"

  echo "::group::Verify readiness and run smoke tests"
  for svc in api worker scheduler proxy; do
    cid="$(run_compose ps -q --status running "$svc" | head -n1 || true)"
    [ -n "$cid" ] || { echo "::error::Expected service '$svc' to be running after deploy" >&2; exit 1; }
  done

  run_compose exec -T api bash -c \
    "exec 3<>/dev/tcp/127.0.0.1/5150 && printf 'GET /_readiness HTTP/1.0\r\nHost: localhost\r\n\r\n' >&3 && head -n1 <&3 | grep -q ' 200 '"
  run_compose exec -T proxy \
    wget -q -O /dev/null --no-check-certificate https://127.0.0.1/_readiness
  echo "Readiness probes passed on api and proxy."

  base_url="${DEPLOY_BASE_URL:-}"
  if [ -z "$base_url" ]; then
    if [ "$ENVIRONMENT" = "dev" ]; then
      echo "::error::DEPLOY_BASE_URL must be configured for dev smoke check (refusing localhost:443 fallback)" >&2
      exit 1
    fi
    mapped_port="$(run_compose port proxy 443 2>/dev/null | head -n1 | sed -n 's/.*:\([0-9][0-9]*\)$/\1/p' || true)"
    if [ -z "$mapped_port" ] && [ -n "$ENV_FILE_PATH" ]; then
      mapped_port="$(sed -n 's/^PROXY_HTTPS_PORT=\([0-9]*\).*/\1/p' "$ENV_FILE_PATH" | head -n1 || true)"
    fi
    if [ -z "$mapped_port" ]; then
      echo "::error::Unable to determine HTTPS port for $ENVIRONMENT smoke check and DEPLOY_BASE_URL is empty" >&2
      exit 1
    fi
    base_url="https://localhost:${mapped_port}"
  fi

  smoke_compose_joined="$(IFS=','; echo "${COMPOSE_PATHS[*]}")"
  export SMOKE_COMPOSE_FILE="${COMPOSE_PATHS[0]}"
  export SMOKE_COMPOSE_FILES="$smoke_compose_joined"
  export SMOKE_PROJECT_DIR="$DEPLOY_DIR_ABS"
  export SMOKE_ENV_FILE="$ENV_FILE_PATH"
  export SMOKE_RUN_STORAGE_PROBE="${SMOKE_RUN_STORAGE_PROBE:-0}"
  export SMOKE_CURL_OPTS="${SMOKE_CURL_OPTS:--k}"
  if [ -n "${SMOKE_MAILPIT_URL:-}" ] && [ "${SMOKE_MAILPIT_URL}" != "off" ]; then
    export SMOKE_MAILPIT_URL
  else
    unset SMOKE_MAILPIT_URL || true
  fi

  (cd "$DEPLOY_DIR_ABS" && bash "${GITHUB_WORKSPACE}/deploy/smoke.sh" "$base_url")
  echo "::endgroup::"

  echo "::group::Record deployment state"
  state_dir="$(dirname "$STATE_FILE")"
  mkdir -p "$state_dir"
  chmod 700 "$state_dir"

  if [ -f "$STATE_FILE" ] && [ "$IS_ROLLBACK" != "true" ] && [ "$FORCE" != "true" ]; then
    latest_sha="$(json_get "$STATE_FILE" "commit_sha" 2>/dev/null || true)"
    if [[ "$latest_sha" =~ ^[0-9a-f]{40}$ ]] \
       && [ "$latest_sha" != "$SHA" ] \
       && [ "$latest_sha" != "${PLAN_LAST_SHA:-}" ] \
       && git cat-file -e "${latest_sha}^{commit}" 2>/dev/null \
       && git merge-base --is-ancestor "$SHA" "$latest_sha" 2>/dev/null; then
      echo "::error::Refusing to overwrite newer deployment state ($latest_sha) with older commit ($SHA)." >&2
      exit 1
    fi
  fi

  deployed_at="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
  tmp_state="$(umask 077 && mktemp "${state_dir}/.${ENVIRONMENT}.json.tmp.XXXXXX")"
  trap 'rm -f "$tmp_state"; cleanup_docker_config' EXIT

  if command -v python3 >/dev/null 2>&1; then
    python3 - "$STATE_FILE" "$tmp_state" "$ENVIRONMENT" "$SHA" "$DEPLOYABLE_HASH" "$TAG" "$IMAGE_DIGEST" "$IMAGE_REF" "$CURRENT_RECORDED_IMAGE_REF" "$deployed_at" "$GITHUB_RUN_ID" "$KEEP_IMAGES" <<'PY'
import json, os, sys
state_file, tmp_file, env_name, sha, tree_hash, tag, digest, image_ref, fallback_prev, deployed_at, run_id, keep_n = sys.argv[1:]
keep_n = max(3, int(keep_n))
old = {}
if os.path.exists(state_file):
    try:
        with open(state_file, "r", encoding="utf-8") as f:
            old = json.load(f)
    except Exception:
        old = {}
prev_ref = old.get("image_ref") or fallback_prev or ""
if prev_ref == image_ref:
    prev_ref = old.get("previous_image_ref") or ""
history = [image_ref]
for item in [old.get("image_ref"), *(old.get("retained_images") or []), prev_ref]:
    if isinstance(item, str) and item and item not in history:
        history.append(item)
payload = {
    "environment": env_name,
    "commit_sha": sha,
    "deployable_hash": tree_hash,
    "image_tag": tag,
    "image_digest": digest,
    "image_ref": image_ref,
    "previous_image_ref": prev_ref,
    "retained_images": history[: max(keep_n, 5)],
    "smoke_passed": True,
    "deployed_at": deployed_at,
    "run_id": str(run_id),
}
with open(tmp_file, "w", encoding="utf-8") as f:
    json.dump(payload, f, indent=2)
    f.write("\n")
PY
  else
    old_ref="$(jq -r '.image_ref // "" | if type == "string" then . else "" end' "$STATE_FILE" 2>/dev/null || true)"
    old_prev="$(jq -r '.previous_image_ref // "" | if type == "string" then . else "" end' "$STATE_FILE" 2>/dev/null || true)"
    prev_ref="${old_ref:-${CURRENT_RECORDED_IMAGE_REF:-}}"
    [ "$prev_ref" = "$IMAGE_REF" ] && prev_ref="$old_prev"
    old_hist="$(jq -c 'if (.retained_images | type) == "array" then .retained_images else [] end' "$STATE_FILE" 2>/dev/null || echo '[]')"
    jq -n \
      --arg env_name "$ENVIRONMENT" \
      --arg sha "$SHA" \
      --arg tree_hash "$DEPLOYABLE_HASH" \
      --arg tag "$TAG" \
      --arg digest "$IMAGE_DIGEST" \
      --arg image_ref "$IMAGE_REF" \
      --arg prev_ref "$prev_ref" \
      --arg deployed_at "$deployed_at" \
      --arg run_id "$GITHUB_RUN_ID" \
      --argjson old_hist "$old_hist" \
      --argjson keep_n "$(( KEEP_IMAGES > 5 ? KEEP_IMAGES : 5 ))" \
      '{
        environment: $env_name,
        commit_sha: $sha,
        deployable_hash: $tree_hash,
        image_tag: $tag,
        image_digest: $digest,
        image_ref: $image_ref,
        previous_image_ref: $prev_ref,
        retained_images: (
          reduce (([$image_ref, $prev_ref] + $old_hist)[] | select(type == "string" and length > 0)) as $x
            ([]; if index($x) then . else . + [$x] end)
        )[:$keep_n],
        smoke_passed: true,
        deployed_at: $deployed_at,
        run_id: $run_id
      }' > "$tmp_state"
  fi

  chmod 600 "$tmp_state"
  if command -v jq >/dev/null 2>&1; then
    jq -e '.commit_sha and .image_tag and .image_digest and .image_ref' "$tmp_state" >/dev/null
  else
    python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); assert all(d.get(k) for k in ("commit_sha","image_tag","image_digest","image_ref"))' "$tmp_state"
  fi
  mv -f "$tmp_state" "$STATE_FILE"

  # Update Dev secrets compose fallback image ref only after smoke tests & state succeed.
  if [ "$ENVIRONMENT" = "dev" ]; then
    bash "${GITHUB_WORKSPACE}/deploy/ci/render-dev-secrets.sh" "$DEPLOY_DIR_ABS" "$IMAGE_REF"
  fi

  {
    echo "### $ENVIRONMENT deploy succeeded"
    echo "- commit: \`$SHA\`"
    echo "- deployable hash: \`$DEPLOYABLE_HASH\`"
    echo "- image: \`$IMAGE_REF\`"
    echo "- maintenance: \`$MAINTENANCE\` | rollback: \`$IS_ROLLBACK\`"
    echo "- recorded at: \`$deployed_at\` (run \`$GITHUB_RUN_ID\`)"
  } >> "$GITHUB_STEP_SUMMARY"
  echo "Recorded deployment state to $STATE_FILE"
  echo "::endgroup::"

  echo "::group::Clean up old ${ENVIRONMENT} images (namespace-isolated)"
  declare -A protected_ids=()

  protect_ref() {
    local ref="$1" id=""
    [ -n "$ref" ] || return 0
    id="$(docker image inspect --format '{{.Id}}' "$ref" 2>/dev/null || true)"
    [ -n "$id" ] && protected_ids["$id"]=1
    return 0
  }

  protect_state_file() {
    local sf="$1"
    [ -r "$sf" ] || return 0
    if command -v jq >/dev/null 2>&1; then
      while IFS= read -r rref; do
        protect_ref "$rref"
      done < <(jq -r '(.image_ref // empty), (.previous_image_ref // empty), (.retained_images[]? // empty)' "$sf" 2>/dev/null || true)
    else
      while IFS= read -r rref; do
        protect_ref "$rref"
      done < <(python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); print("\n".join([x for x in [d.get("image_ref",""), d.get("previous_image_ref",""), *(d.get("retained_images") or [])] if isinstance(x,str) and x]))' "$sf" 2>/dev/null || true)
    fi
  }

  tag_in_env_namespace() {
    local t="$1"
    if [ "$ENVIRONMENT" = "dev" ]; then
      [[ "$t" == dev-* ]]
    else
      [[ "$t" != dev-* ]] && [ "$t" != "latest" ]
    fi
  }

  protect_ref "${IMAGE_REPOSITORY}@${IMAGE_DIGEST}"
  protect_ref "${IMAGE_REPOSITORY}:latest"

  # Protect all images referenced by any container visible to the current Docker context.
  while IFS= read -r cimg; do
    [ -n "$cimg" ] && protect_ref "$cimg"
  done < <(docker ps -a --format '{{.Image}}' 2>/dev/null || true)

  # Protect retained rollback images from this environment's state file.
  protect_state_file "$STATE_FILE"

  # Collect image IDs belonging to this environment's tag namespace while protecting any image
  # carrying a tag from another environment or :latest.
  env_image_ids=()
  declare -A seen_env_ids=()
  while IFS=$'\t' read -r itag img_id; do
    [ -n "$img_id" ] || continue
    if [ "$itag" != "<none>" ] && ! tag_in_env_namespace "$itag"; then
      protected_ids["$img_id"]=1
      continue
    fi
    if [ -z "${seen_env_ids[$img_id]+x}" ]; then
      seen_env_ids["$img_id"]=1
      env_image_ids+=("$img_id")
    fi
  done < <(docker images --no-trunc --format '{{.Tag}}\t{{.ID}}' "$IMAGE_REPOSITORY" 2>/dev/null || true)

  protected_app_count=0
  for img_id in "${env_image_ids[@]}"; do
    if [ -n "${protected_ids[$img_id]+x}" ]; then
      protected_app_count=$((protected_app_count + 1))
      continue
    fi
    if [ "$protected_app_count" -lt "$KEEP_IMAGES" ]; then
      protected_ids["$img_id"]=1
      protected_app_count=$((protected_app_count + 1))
    fi
  done

  removed=0
  while IFS=$'\t' read -r tag digest id; do
    [ -n "$id" ] || continue
    if [ -n "${protected_ids[$id]+x}" ]; then
      continue
    fi
    if [ -n "$tag" ] && [ "$tag" != "<none>" ] && ! tag_in_env_namespace "$tag"; then
      continue
    fi
    if [ -n "$tag" ] && [ "$tag" != "<none>" ]; then
      docker rmi "${IMAGE_REPOSITORY}:${tag}" >/dev/null 2>&1 && removed=$((removed + 1)) || true
    fi
    if [ -n "$digest" ] && [ "$digest" != "<none>" ]; then
      docker rmi "${IMAGE_REPOSITORY}@${digest}" >/dev/null 2>&1 && removed=$((removed + 1)) || true
    fi
  done < <(docker images --digests --no-trunc --format '{{.Tag}}\t{{.Digest}}\t{{.ID}}' "$IMAGE_REPOSITORY" 2>/dev/null || true)

  echo "Image cleanup finished (removed $removed obsolete ref(s); protected ${#protected_ids[@]} image ID(s); volumes untouched)."
  echo "::endgroup::"
}

main "$@"
