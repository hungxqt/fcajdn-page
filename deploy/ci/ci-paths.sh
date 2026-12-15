#!/usr/bin/env bash
# Decide which CI job groups a pull request needs (docs/CI_CD_PIPELINE.md §3.1).
#
#   printf '%s\n' <changed repo-relative paths> | deploy/ci/ci-paths.sh
#
# Prints three lines, each `true` or `false`:
#   rust=      fmt, clippy, cargo test, cargo audit/deny   (Rust sources, tests, config, files the tests read)
#   frontend=  frontend lint, unit tests and build          (anything under frontend/)
#   image=     production image build + Trivy scan          (everything that ends up in the image)
#
# Fail closed: an empty list, 3000 or more paths (the GitHub files API caps at 3000), or any path
# that is not classified below turns every group on. Only the explicit ignore list at the bottom
# (docs, agent notes, deploy tooling that CI does not exercise) can leave a group off.
set -euo pipefail

rust=false
frontend=false
image=false
all=false
count=0

# Keep identical to is_deployable() in deploy/ci/deploy-paths.sh; test-ci-paths.sh fails on drift.
is_image_input() {
  case "$1" in
    */__tests__/*|*.test.ts|*.test.tsx|*.spec.ts|*.spec.tsx|*.md) return 1 ;;
    src/*|migration/*|Cargo.toml|Cargo.lock|rust-toolchain.toml|.cargo/config.toml) return 0 ;;
    config/production.yaml|Dockerfile|.dockerignore) return 0 ;;
    frontend/src/*|frontend/public/*|frontend/index.html) return 0 ;;
    frontend/package.json|frontend/package-lock.json|frontend/vite.config.ts|frontend/tsconfig*.json) return 0 ;;
  esac
  return 1
}

while IFS= read -r f; do
  [ -n "$f" ] || continue
  count=$((count + 1))
  known=0

  # A change to the CI definition turns every group on, so the PR runs the jobs it edits.
  # This classifier and its self-test switch no job group on: the `changes` job itself always runs
  # the classifier self-test (deploy/ci/test-ci-paths.sh) on every PR.
  case "$f" in
    .github/workflows/ci.yaml) rust=true; frontend=true; image=true; known=1 ;;
    deploy/ci/ci-paths.sh|deploy/ci/test-ci-paths.sh) known=1 ;;
  esac

  # Rust build/test inputs, including the deploy files the Rust tests read from disk
  # (tests/queue/db_roles.rs, tests_e2e and the monitoring/nginx checks).
  case "$f" in
    src/*|migration/*|tests/*|tests_e2e/*|examples/*|config/*|Cargo.toml|Cargo.lock|rust-toolchain.toml|.cargo/*|deny.toml) rust=true; known=1 ;;
    deploy/postgres/*|deploy/nginx/*|deploy/monitoring/*|deploy/docker-compose.prod.yml|deploy/.env.prod.example) rust=true; known=1 ;;
  esac

  # Frontend. The Rust e2e tests read the built SPA entry (frontend/dist/index.html), package.json and
  # tsconfig, so changes to those build-contract files also run the Rust tests.
  case "$f" in
    frontend/*)
      frontend=true
      known=1
      case "$f" in
        frontend/index.html|frontend/package.json|frontend/tsconfig*.json|frontend/vite.config.ts) rust=true ;;
      esac
      ;;
  esac

  if is_image_input "$f"; then image=true; known=1; fi
  case "$f" in
    .trivyignore.yaml) image=true; known=1 ;;
  esac

  # Explicitly not exercised by CI. Anything else is unclassified and runs everything.
  case "$f" in
    docs/*|*.md|.agents/*|.claude/*|.gitignore|skills-lock.json|docker-compose.yml|.env.example|\
    .github/dependabot.yml|.github/workflows/deploy.yml|.github/workflows/deploy-dev.yml|\
    .github/workflows/reusable-deploy.yml|.github/workflows/cache-cleanup.yml|deploy/*) known=1 ;;
  esac

  if [ "$known" = 0 ]; then
    echo "unclassified path '$f': running everything" >&2
    all=true
  fi
done

if [ "$count" -eq 0 ]; then
  echo "empty change list: running everything" >&2
  all=true
fi
if [ "$count" -ge 3000 ]; then
  echo "${count} changed paths reaches the API listing cap: running everything" >&2
  all=true
fi

if [ "$all" = true ]; then
  rust=true
  frontend=true
  image=true
fi

echo "rust=${rust}"
echo "frontend=${frontend}"
echo "image=${image}"
