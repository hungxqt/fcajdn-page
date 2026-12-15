#!/usr/bin/env bash
# Self-test for deploy/ci/ci-paths.sh. Runs in the `changes` job of ci.yaml on every pull request.
#
#   bash deploy/ci/test-ci-paths.sh
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
fail=0

# check <name> <expected "rust=.. frontend=.. image=.."> <path>...
check() {
  local name="$1" expected="$2"
  shift 2
  local got
  got="$(printf '%s\n' "$@" | "$here/ci-paths.sh" 2>/dev/null | tr '\n' ' ' | sed 's/ $//')"
  if [ "$got" = "$expected" ]; then
    echo "ok   $name"
  else
    echo "FAIL $name: expected [$expected] got [$got]"
    fail=1
  fi
}

none="rust=false frontend=false image=false"
all="rust=true frontend=true image=true"

check "docs only"                    "$none"                                    docs/SYSTEM_DESIGN.md README.md
check "agent notes only"             "$none"                                    .agents/HANDOFF.md
check "deploy tooling only"          "$none"                                    deploy/ci/deploy-paths.sh deploy/release.sh deploy/docker-compose.dev.yml
check "deploy.yml only"              "$none"                                    .github/workflows/deploy.yml .github/workflows/deploy-dev.yml .github/workflows/reusable-deploy.yml
check "backend source"               "rust=true frontend=false image=true"      src/app.rs
check "backend test only"            "rust=true frontend=false image=false"     tests/requests/auth.rs
check "e2e test only"                "rust=true frontend=false image=false"     tests_e2e/tier1_features/x.rs
check "cargo lock"                   "rust=true frontend=false image=true"      Cargo.lock
check "migration"                    "rust=true frontend=false image=true"      migration/src/lib.rs
check "production config"            "rust=true frontend=false image=true"      config/production.yaml
check "development config"           "rust=true frontend=false image=false"     config/development.yaml
check "db roles sql read by tests"   "rust=true frontend=false image=false"     deploy/postgres/harden.sql
check "frontend page"                "rust=false frontend=true image=true"      frontend/src/pages/A.tsx
check "frontend test only"           "rust=false frontend=true image=false"     frontend/src/components/__tests__/A.test.tsx
check "frontend eslint config"       "rust=false frontend=true image=false"     frontend/eslint.config.js
check "frontend lockfile"            "rust=false frontend=true image=true"      frontend/package-lock.json
check "frontend index.html"          "rust=true frontend=true image=true"       frontend/index.html
check "frontend package.json"        "rust=true frontend=true image=true"       frontend/package.json
check "frontend plus docs"           "rust=false frontend=true image=true"      docs/a.md frontend/src/x.ts
check "backend plus frontend"        "$all"                                     src/app.rs frontend/src/x.ts
check "ci.yaml"                      "$all"                                     .github/workflows/ci.yaml
check "classifier itself"            "$none"                                    deploy/ci/ci-paths.sh
check "unclassified path"            "$all"                                     scripts/new.sh
check "unclassified next to docs"    "$all"                                     docs/a.md scripts/new.sh
check "empty list"                   "$all"

big="$(seq 1 3000 | sed 's#^#docs/f#')"
got="$(printf '%s\n' "$big" | "$here/ci-paths.sh" 2>/dev/null | tr '\n' ' ' | sed 's/ $//')"
if [ "$got" = "$all" ]; then echo "ok   3000 paths (API cap)"; else echo "FAIL 3000 paths: [$got]"; fail=1; fi

# The image inputs must stay identical to what the deploy workflow treats as deployable.
eval "$(sed -n '/^is_deployable()/,/^}/p' "$here/deploy-paths.sh")"
samples=(
  src/lib.rs migration/m1.rs Cargo.toml Cargo.lock rust-toolchain.toml .cargo/config.toml
  config/production.yaml config/development.yaml config/test.yaml Dockerfile .dockerignore
  frontend/src/a.tsx frontend/src/components/__tests__/a.test.tsx frontend/src/a.test.ts
  frontend/public/x.png frontend/index.html frontend/package.json frontend/package-lock.json
  frontend/vite.config.ts frontend/tsconfig.json frontend/tsconfig.app.json frontend/eslint.config.js
  docs/a.md tests/a.rs tests_e2e/a.rs deploy/release.sh deploy/postgres/harden.sql
)
for p in "${samples[@]}"; do
  want=false
  if is_deployable "$p"; then want=true; fi
  have="$(printf '%s\n' "$p" | "$here/ci-paths.sh" 2>/dev/null | sed -n 's/^image=//p')"
  if [ "$want" = "$have" ]; then
    :
  else
    echo "FAIL parity for $p: deploy-paths.sh says $want, ci-paths.sh says $have"
    fail=1
  fi
done
[ "$fail" = 0 ] && echo "ok   image inputs match deploy-paths.sh (${#samples[@]} samples)"

exit "$fail"
