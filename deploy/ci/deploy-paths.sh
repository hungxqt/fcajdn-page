#!/usr/bin/env bash
# Decide whether a commit range needs a build + deploy, or compute the deterministic hash
# of all deployable files for a commit (docs/CI_CD_PIPELINE.md).
#
#   deploy/ci/deploy-paths.sh <base-sha|""> <head-sha>
#   deploy/ci/deploy-paths.sh --tree-hash <commit-sha>
#
# Prints `true` or `false` on stdout; the matching (deployable) files go to stderr for the log.
# Only backend and frontend *source* changes deploy: everything that ends up inside the runtime image
# (Rust sources, migrations, Cargo manifests, production config, Dockerfile, SPA sources and build
# config). Docs, tests, CI files and deploy/ scripts never trigger a deploy on their own.
#
# An empty or unknown base (first run, history rewritten, state missing) means "deploy".
set -euo pipefail

is_deployable() {
  case "$1" in
    # Tests and test-only files never change the shipped image.
    */__tests__/*|*.test.ts|*.test.tsx|*.spec.ts|*.spec.tsx|*.md) return 1 ;;
    # Backend source + everything the Rust build reads.
    src/*|migration/*|Cargo.toml|Cargo.lock|rust-toolchain.toml|.cargo/config.toml) return 0 ;;
    config/production.yaml|Dockerfile|.dockerignore) return 0 ;;
    # Frontend source + everything the Vite build reads (not lint config).
    frontend/src/*|frontend/public/*|frontend/index.html) return 0 ;;
    frontend/package.json|frontend/package-lock.json|frontend/vite.config.ts|frontend/tsconfig*.json) return 0 ;;
  esac
  return 1
}

calc_sha256_stdin() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum | awk '{print $1}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 | awk '{print $1}'
  else
    echo "::error::Neither sha256sum nor shasum is available" >&2
    return 1
  fi
}

if [ "${1:-}" = "--tree-hash" ]; then
  target="${2:?usage: deploy-paths.sh --tree-hash <commit-sha>}"
  sha="$(git rev-parse --verify "${target}^{commit}")"
  git ls-tree -r --full-tree "$sha" \
    | while IFS=$'\t' read -r meta path; do
        [ -n "$path" ] || continue
        if is_deployable "$path"; then
          printf '%s\t%s\n' "$meta" "$path"
        fi
      done \
    | LC_ALL=C sort \
    | calc_sha256_stdin
  exit 0
fi

base="${1:-}"
head="${2:?usage: deploy-paths.sh <base-sha> <head-sha>}"

if [ -z "$base" ] || ! git cat-file -e "${base}^{commit}" 2>/dev/null; then
  echo "no usable base commit ('${base:-<empty>}'); treating as full deploy" >&2
  echo true
  exit 0
fi

if [ "$(git rev-parse "$base")" = "$(git rev-parse "$head")" ]; then
  echo "head ${head} is already deployed" >&2
  echo false
  exit 0
fi

changed_files="$(git diff --no-renames --name-only "$base" "$head")"
matched=0
while IFS= read -r f; do
  [ -n "$f" ] || continue
  if is_deployable "$f"; then
    echo "  deployable change: $f" >&2
    matched=1
  fi
done <<< "$changed_files"

if [ "$matched" = 1 ]; then echo true; else echo "no backend/frontend source changes in ${base}..${head}" >&2; echo false; fi
