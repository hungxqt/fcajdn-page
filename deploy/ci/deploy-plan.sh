#!/usr/bin/env bash
# Plan job logic for reusable-deploy.yml (Dev & Production).
# Evaluates ancestry, deployment state, path changes, nginx/postgres changes, and
# Build-Once-Deploy-Many digest promotion eligibility.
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
  elif command -v python3 >/dev/null 2>&1; then
    python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); v=d.get(sys.argv[2],""); print(v if isinstance(v,str) else "")' "$file" "$key"
  else
    echo "::error::Neither jq nor python3 is available on the self-hosted runner" >&2
    return 1
  fi
}

json_get_bool() {
  local file="$1" key="$2"
  if command -v jq >/dev/null 2>&1; then
    jq -r --arg k "$key" 'if .[$k] == true then "true" else "false" end' "$file"
  elif command -v python3 >/dev/null 2>&1; then
    python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); print("true" if d.get(sys.argv[2]) is True else "false")' "$file" "$key"
  else
    echo "false"
  fi
}

environment="${ENVIRONMENT:?ENVIRONMENT is required}"
target_branch="${TARGET_BRANCH:?TARGET_BRANCH is required}"
compose_project="${COMPOSE_PROJECT_NAME:?COMPOSE_PROJECT_NAME is required}"
deploy_dir_raw="${DEPLOY_DIR:?DEPLOY_DIR is required}"
state_file_raw="${DEPLOY_STATE_FILE:-.deploy-state/${environment}.json}"
peer_state_raw="${PEER_STATE_FILE:-}"
enable_promote="${ENABLE_PROMOTE:-false}"
publish_latest_allowed="${PUBLISH_LATEST_ALLOWED:-false}"

maintenance="${INPUT_MAINTENANCE:-false}"
force="${INPUT_FORCE:-false}"
input_ref="${INPUT_REF:-}"
input_promote_digest="${INPUT_PROMOTE_DIGEST:-}"
default_sha="${DEFAULT_SHA:?DEFAULT_SHA is required}"
manual="${MANUAL:-false}"

case "$maintenance" in
  true|false) ;;
  *) echo "::error::Invalid maintenance input: '$maintenance'" >&2; exit 1 ;;
esac
case "$force" in
  true|false) ;;
  *) echo "::error::Invalid force input: '$force'" >&2; exit 1 ;;
esac
case "$enable_promote" in
  true|false) ;;
  *) echo "::error::Invalid enable_promote input: '$enable_promote'" >&2; exit 1 ;;
esac
case "$publish_latest_allowed" in
  true|false) ;;
  *) echo "::error::Invalid publish_latest_allowed input: '$publish_latest_allowed'" >&2; exit 1 ;;
esac
if [ -n "$input_promote_digest" ] && [[ ! "$input_promote_digest" =~ ^sha256:[0-9a-f]{64}$ ]]; then
  echo "::error::Invalid promote_digest format (expected sha256:<64-hex>): '$input_promote_digest'" >&2
  exit 1
fi

target="$default_sha"
if [ -n "$input_ref" ]; then
  if [[ ! "$input_ref" =~ ^[A-Za-z0-9][A-Za-z0-9._/-]{0,127}$ ]] || [[ "$input_ref" == *..* ]]; then
    echo "::error::Invalid ref input format: '$input_ref'" >&2
    exit 1
  fi
  target="$input_ref"
fi

git fetch --no-tags --quiet origin "$target_branch" || true
sha="$(git rev-parse --verify "${target}^{commit}")"
git merge-base --is-ancestor "$sha" "origin/${target_branch}" \
  || { echo "::error::$sha is not reachable from origin/${target_branch}" >&2; exit 1; }
branch_head="$(git rev-parse --verify "origin/${target_branch}^{commit}")"
tag="${sha:0:12}"
deployable_hash="$(bash deploy/ci/deploy-paths.sh --tree-hash "$sha")"

deploy_dir="$(resolve_path "$deploy_dir_raw" "$HOME")"
[ -d "$deploy_dir" ] || {
  echo "::error::DEPLOY_DIR does not exist on the host for environment '$environment': $deploy_dir" >&2
  exit 1
}
deploy_dir_abs="$(cd "$deploy_dir" && pwd -P)"
ws_abs="$(cd "$GITHUB_WORKSPACE" && pwd -P)"
case "$deploy_dir_abs" in
  "$ws_abs"|"$ws_abs"/*)
    echo "::error::DEPLOY_DIR ($deploy_dir_abs) must be outside GITHUB_WORKSPACE ($ws_abs)" >&2
    exit 1
    ;;
esac

state_file="$(resolve_path "$state_file_raw" "$deploy_dir_abs")"
case "$state_file" in
  "$ws_abs"|"$ws_abs"/*)
    echo "::error::DEPLOY_STATE_FILE ($state_file) must be outside GITHUB_WORKSPACE ($ws_abs)" >&2
    exit 1
    ;;
esac

last=""
state_source="none"
if [ -f "$state_file" ]; then
  if candidate="$(json_get "$state_file" "commit_sha" 2>/dev/null)" && [[ "$candidate" =~ ^[0-9a-f]{40}$ ]]; then
    last="$candidate"
    state_source="state-file"
  else
    echo "::warning::Deployment state file $state_file is missing a valid commit_sha; attempting container metadata recovery."
  fi
else
  echo "Deployment state file $state_file does not exist yet; checking running containers for recovery metadata."
fi

if [ -z "$last" ] && command -v docker >/dev/null 2>&1; then
  api_cid="$(docker ps -q \
    --filter "label=com.docker.compose.project=${compose_project}" \
    --filter "label=com.docker.compose.service=api" | head -n1 || true)"
  if [ -n "$api_cid" ]; then
    recovered_rev="$(docker inspect --format '{{index .Config.Labels "org.opencontainers.image.revision"}}' "$api_cid" 2>/dev/null || true)"
    if [[ "$recovered_rev" =~ ^[0-9a-f]{40}$ ]] \
       && git cat-file -e "${recovered_rev}^{commit}" 2>/dev/null \
       && git merge-base --is-ancestor "$recovered_rev" "origin/${target_branch}" 2>/dev/null; then
      last="$recovered_rev"
      state_source="recovered-container-label"
      echo "Recovered last deployed commit $last from running api container label ($compose_project)."
    fi
  fi
fi

echo "env=$environment state_source=$state_source last=${last:-<none>} target=$sha branch_head=$branch_head deployable_hash=$deployable_hash"

deploy=false
is_rollback=false
publish_latest=false

if [ -n "$last" ] && [ "$last" != "$sha" ] \
   && git cat-file -e "${last}^{commit}" 2>/dev/null \
   && git merge-base --is-ancestor "$sha" "$last"; then
  if [ "$manual" = "true" ]; then
    echo "Manual rollback requested to ancestor commit $sha (currently running $last)."
    deploy=true
    is_rollback=true
    publish_latest=false
  else
    echo "Target $sha is older than currently deployed commit $last; skipping queued push."
    deploy=false
  fi
elif [ "$manual" = "true" ] && [ -n "$last" ] \
     && ! git merge-base --is-ancestor "$last" "$sha" 2>/dev/null; then
  echo "Manual deployment to non-descendant commit $sha (currently running $last); treating as rollback."
  deploy=true
  is_rollback=true
  publish_latest=false
elif [ "$manual" = "true" ] && [ "$force" = "true" ]; then
  deploy=true
  if [ -n "$input_ref" ] && [ "$sha" != "$branch_head" ]; then
    echo "Manual forced deployment of pinned historical commit $sha; preserving existing :latest tag."
    is_rollback=true
    publish_latest=false
  elif [ "$publish_latest_allowed" = "true" ]; then
    publish_latest=true
  fi
else
  deploy="$(bash deploy/ci/deploy-paths.sh "$last" "$sha")"
  if [ "$deploy" = "true" ]; then
    if [ "$manual" = "true" ] && [ -n "$input_ref" ] && [ "$sha" != "$branch_head" ]; then
      is_rollback=true
      publish_latest=false
    elif [ "$publish_latest_allowed" = "true" ]; then
      publish_latest=true
    fi
  fi
fi

update_nginx=false
update_postgres=false
if [ "$deploy" = "true" ] && [ -n "$last" ] && git cat-file -e "${last}^{commit}" 2>/dev/null; then
  if [ -n "$(git diff --no-renames --name-only "$last" "$sha" -- deploy/nginx)" ]; then
    update_nginx=true
  fi
  if [ -n "$(git diff --no-renames --name-only "$last" "$sha" -- deploy/postgres)" ]; then
    update_postgres=true
  fi
fi

promote_digest=""
expected_image_revision="$sha"
promotion_source="none"

if [ "$deploy" = "true" ] && [ "$enable_promote" = "true" ] && [ "$is_rollback" != "true" ]; then
  if [ -n "$input_promote_digest" ]; then
    promote_digest="$input_promote_digest"
    promotion_source="manual-input"
  elif [ -n "$peer_state_raw" ]; then
    peer_state_path="$(resolve_path "$peer_state_raw" "$deploy_dir_abs")"
    peer_state_dir="$(dirname "$peer_state_path")"
    manifest_file="${peer_state_dir}/releases/${deployable_hash}.json"
    candidate_file=""
    if [ -r "$manifest_file" ]; then
      candidate_file="$manifest_file"
    elif [ -r "$peer_state_path" ]; then
      candidate_file="$peer_state_path"
    fi
    if [ -n "$candidate_file" ]; then
      cand_hash="$(json_get "$candidate_file" "deployable_hash" 2>/dev/null || true)"
      cand_digest="$(json_get "$candidate_file" "image_digest" 2>/dev/null || true)"
      cand_src_sha="$(json_get "$candidate_file" "source_commit_sha" 2>/dev/null || true)"
      [ -n "$cand_src_sha" ] || cand_src_sha="$(json_get "$candidate_file" "commit_sha" 2>/dev/null || true)"
      cand_smoke="$(json_get_bool "$candidate_file" "smoke_passed" 2>/dev/null || echo "false")"
      if [ "$cand_hash" = "$deployable_hash" ] \
         && [ "$cand_smoke" = "true" ] \
         && [[ "$cand_digest" =~ ^sha256:[0-9a-f]{64}$ ]]; then
        promote_digest="$cand_digest"
        if [[ "$cand_src_sha" =~ ^[0-9a-f]{40}$ ]]; then
          expected_image_revision="$cand_src_sha"
        fi
        promotion_source="$(basename "$candidate_file")"
      fi
    fi
  fi
fi

{
  echo "deploy=$deploy"
  echo "sha=$sha"
  echo "tag=$tag"
  echo "deployable_hash=$deployable_hash"
  echo "last_sha=$last"
  echo "is_rollback=$is_rollback"
  echo "publish_latest=$publish_latest"
  echo "maintenance=$maintenance"
  echo "force=$force"
  echo "update_nginx=$update_nginx"
  echo "update_postgres=$update_postgres"
  echo "promote_digest=$promote_digest"
  echo "expected_image_revision=$expected_image_revision"
  echo "promotion_source=$promotion_source"
} >> "$GITHUB_OUTPUT"

{
  echo "### Deploy plan ($environment)"
  echo "- target: \`$sha\` (\`$tag\`)"
  echo "- deployable tree hash: \`$deployable_hash\`"
  echo "- last deployed: \`${last:-none}\` (source: \`$state_source\`)"
  echo "- deploy: **$deploy**"
  echo "- rollback: \`$is_rollback\` (publish \`:latest\`: \`$publish_latest\`)"
  echo "- promote digest: \`${promote_digest:-none}\` (source: \`$promotion_source\`)"
  echo "- update nginx: \`$update_nginx\` | update postgres image: \`$update_postgres\`"
} >> "$GITHUB_STEP_SUMMARY"
