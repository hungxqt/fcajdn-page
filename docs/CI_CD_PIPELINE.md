# CI/CD Pipeline Architecture

This document defines the continuous integration (`.github/workflows/ci.yaml`), cache maintenance (`.github/workflows/cache-warm.yml`, `.github/workflows/cache-cleanup.yml`), and continuous delivery (`.github/workflows/deploy.yml`) architecture for `event_platform`.

## 1. CI and CD Responsibilities

| Workflow | Trigger | Runner | Responsibility |
|---|---|---|---|
| **CI** (`ci.yaml`) | `pull_request` | GitHub-hosted (`ubuntu-latest`) | Path classification (`deploy/ci/ci-paths.sh`), `cargo fmt`, `cargo clippy`, TypeScript binding drift check, frontend lint/test/build (`npm ci --ignore-scripts`), Rust unit/integration/migration/E2E tests, `cargo audit`, `cargo deny check`, Docker image build and Trivy vulnerability/secret scan, Playwright browser E2E. |
| **Cache Warm** (`cache-warm.yml`) | `push` to `main` (manifests/CI), weekly cron, manual | GitHub-hosted (`ubuntu-latest`) | Pre-warms `rust-tests` and `clippy` caches on `main` for pull requests. |
| **Cache Cleanup** (`cache-cleanup.yml`) | `pull_request_target` (`closed`) | GitHub-hosted (`ubuntu-latest`) | Deletes closed pull request caches (`refs/pull/<pr>/merge`). |
| **CD** (`deploy.yml`) | `push` to `main`, `workflow_dispatch` (`main` only) | Self-hosted (`plan`, `deploy`) + GitHub-hosted (`build`) | Evaluates deployment necessity against persistent server state, builds and pushes the application image to Docker Hub, pulls by digest on the production host, executes migrations/hardening/doctor/rollout/smoke checks, records state atomically, and prunes old images. |

CI jobs run exclusively on GitHub-hosted runners. Pull Request CI jobs must never run on the production self-hosted runner.

## 2. Target Delivery Flow

```mermaid
flowchart LR
  pr[Pull Request] --> ci[CI workflow<br/>ubuntu-latest]
  ci -- "merge to main" --> plan
  subgraph deploy.yml
    plan["plan<br/>[self-hosted, linux, production]<br/>diff vs server state"] -- "source changed" --> build
    plan -. "no deployable change" .-> skip((stop))
    build["build<br/>ubuntu-latest<br/>Buildx -> Docker Hub"] --> deploy
    deploy["deploy<br/>[self-hosted, linux, production]<br/>env: production"]
  end
  build -- "push tag + digest" --> hub[(Docker Hub<br/>tqhung0105/fcajdn-page)]
  deploy -- "pull by digest" --> hub
  deploy -- "read/write state" --> state[(Server State File)]
  deploy -- "reuse stack" --> compose[Docker Compose<br/>event-platform-prod]
```

## 3. Runner Responsibilities and Prerequisites

### 3.1 GitHub-Hosted Runners (`ubuntu-latest`)
- Execute all CI checks on pull requests (formatting, Clippy, frontend tests/build, unit/integration/migration tests, security scans, Trivy scan, Playwright E2E).
- Execute `deploy.yml` `build` job: builds `Dockerfile` for `linux/amd64` with Docker Buildx, reuses GitHub Actions build cache (`type=gha,scope=event-platform`), pushes to Docker Hub, and emits the exact image tag and `sha256` digest.

### 3.2 Production Self-Hosted Runner
- Installed directly on the production Linux server with labels:
  ```yaml
  runs-on: [self-hosted, linux, production]
  ```
- Executes `deploy.yml` `plan` (evaluates path changes against persistent server state) and `deploy` (uses GitHub Environment `production`).
- Does not rebuild application images and does not use SSH, AWS SSM Run Command, or an intermediary deployment host.

**Server prerequisites:**
- Linux host with Docker Engine and Docker Compose v2 (`docker compose`).
- GitHub Actions self-hosted runner service running under a user with Docker socket access and read/write permissions to `DEPLOY_DIR`.
- Bash, `git`, `curl`, `jq` or `python3`, and `sha256sum` or `shasum`.
- Pre-initialized Compose stack (`event-platform-prod`) and persistent volumes/configurations inside `DEPLOY_DIR`.

## 4. Path-Based Change Detection

### 4.1 CI Path Filtering (`deploy/ci/ci-paths.sh`)
`ci.yaml` runs `deploy/ci/test-ci-paths.sh` and `deploy/ci/ci-paths.sh` in the `changes` job to toggle `rust`, `frontend`, and `image` job groups (failing closed to all groups on empty lists, `>= 3000` paths, or unclassified files).

### 4.2 CD Path Filtering (`deploy/ci/deploy-paths.sh`)
`plan` diffs `<last_deployed_sha>..<target_sha>` via `deploy/ci/deploy-paths.sh`. A build and deploy run only when files shipped inside the application image change:

| Triggers build + deploy | Skipped at `plan` (unless `force=true` or rollback) |
|---|---|
| `src/**`, `migration/**`, `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `.cargo/config.toml` | `docs/**`, `*.md`, `.agents/**`, `.claude/**` |
| `config/production.yaml`, `Dockerfile`, `.dockerignore` | `tests/**`, `tests_e2e/**`, `**/__tests__/**`, `*.test.ts(x)`, `*.spec.ts(x)` |
| `frontend/src/**`, `frontend/public/**`, `frontend/index.html` | `.github/**`, `deploy/**`, `examples/**` |
| `frontend/package.json`, `frontend/package-lock.json`, `frontend/vite.config.ts`, `frontend/tsconfig*.json` | `config/development.yaml`, `config/test*.yaml`, `frontend/eslint.config.js` |

Parity between `deploy/ci/deploy-paths.sh` (`is_deployable`) and `deploy/ci/ci-paths.sh` (`is_image_input`) is enforced by `deploy/ci/test-ci-paths.sh`.

When `deploy/nginx/**` changes alongside an eligible app deployment, `plan` sets `update_nginx=true` so `deploy` updates the proxy image before reloading Nginx. When `deploy/postgres/harden.sql` changes, `deploy` replays it idempotently during grant hardening.

## 5. Docker Hub Image Naming and Tagging

- **Repository:** `tqhung0105/fcajdn-page`
- **Primary immutable tag:** `<sha12>` (first 12 characters of the full 40-character target commit SHA).
- **Convenience tag (`latest`):** Published only on forward releases from `main`. Never overwritten during rollbacks or pinned historical `workflow_dispatch` deployments.
- **Image reuse:** Before building, `build` checks `docker buildx imagetools inspect tqhung0105/fcajdn-page:<sha12>`. When an immutable commit-tagged image already exists on Docker Hub, the build is skipped, its digest is reused, and `:latest` is updated (via `imagetools create --prefer-index=false`) only if `publish_latest=true`.
- **OCI metadata & hardening:** Builds pass `BUILD_SHA=<sha12>`, `provenance: false`, `sbom: false`, and attach labels `org.opencontainers.image.revision=<full_sha>` and `org.opencontainers.image.source=<repo_url>`.
- **Authoritative reference:** `build` passes `image_tag`, `image_digest` (`sha256:...`), and `image_ref` (`tqhung0105/fcajdn-page:<sha12>@sha256:...`) to `deploy`. The `deploy` job cannot start if `build` or push fails, pulls explicitly by `@<digest>`, verifies `RepoDigests` and `org.opencontainers.image.revision`, and tags `<sha12>` locally for retention tracking.

## 6. Required GitHub Actions Secrets and Variables

### 6.1 Secrets
| Name | Scope | Purpose |
|---|---|---|
| `DOCKERHUB_USERNAME` | Repository Secret | Docker Hub username used by `build` on `ubuntu-latest`. |
| `DOCKERHUB_TOKEN` | Repository Secret | Docker Hub access token (Read & Write) used only by `build` on `ubuntu-latest`. Never exposed to the production runner. |
| `DOCKERHUB_PULL_USERNAME` | `production` Environment Secret *(optional if public)* | Separate Docker Hub username for read-only pulls in `deploy`. |
| `DOCKERHUB_PULL_TOKEN` | `production` Environment Secret *(optional if public)* | Separate read-only Docker Hub access token for `deploy`. |

### 6.2 Variables
Configure deployment path variables at **Repository** level so both `plan` and `deploy` can read them:

| Name | Scope | Default | Purpose |
|---|---|---|---|
| `DEPLOY_DIR` | Repository Variable *(required)* | — | Existing deployment directory on the production server (absolute or `~/...`, strictly outside `GITHUB_WORKSPACE`). |
| `DEPLOY_COMPOSE_FILE` | Repository Variable *(optional)* | `docker-compose.local.yml` | Compose file path relative to `DEPLOY_DIR` (or absolute path inside `DEPLOY_DIR`). |
| `DEPLOY_ENV_FILE` | Repository Variable *(optional)* | *(unset)* | Optional `--env-file` path relative to `DEPLOY_DIR` (required if using `deploy/docker-compose.prod.yml` without inline env vars). |
| `DEPLOY_STATE_FILE` | Repository Variable *(optional)* | `${DEPLOY_DIR}/.deploy-state/production.json` | Persistent deployment state file path outside `GITHUB_WORKSPACE`. |
| `DEPLOY_STORAGE_PROVIDER` | Repository Variable *(optional)* | Auto-detected (`minio` / `s3`) | Explicit storage mode override (`s3` or `minio`). |
| `DEPLOY_BASE_URL` | Repository Variable *(optional)* | `https://localhost:<proxy_443_port>` | Base URL passed to `deploy/smoke.sh`. |
| `DEPLOY_KEEP_IMAGES` | Repository Variable *(optional)* | `3` (minimum enforced `3`) | Number of distinct application image IDs retained locally (current + at least 2 previous). |
| `BACKUP_BEFORE_DEPLOY` | Repository Variable *(optional)* | `true` | Pre-migration `pg_dump` on every deployment once `public.events` exists. Set exactly `false` to skip it on non-maintenance deployments (maintenance deployments always dump). Dumps are not rotated by the workflow: prune `${DEPLOY_DIR}/deploy/backups` on the host. |
| `M5_GATE_MODE` | Repository Variable *(optional)* | `auto` | Set `always` to force `deploy/m5_gate.sh verify` before migrations. |
| `SMOKE_RUN_STORAGE_PROBE` | Repository Variable *(optional)* | `0` | Set `1` to run `task submission_file_cleanup` storage probe inside `deploy/smoke.sh`. |
| `PUBLIC_URL` | Repository / Environment Variable *(optional)* | — | Display URL for GitHub Environment `production`. |

## 7. Deployment Directory and Compose Contract

### 7.1 Initial Manual Deployment Contract
The production host is initialized manually from the standalone deployment package containing:
- `docker-compose.local.yml`
- `deploy/postgres/`
- `deploy/nginx/`

The Compose project name is fixed to `event-platform-prod`. Persistent data lives in named Docker volumes (`pgdata`, `miniodata`, `proxy_certs`, `proxy_public_certs`), while runtime credentials and TLS settings remain solely on the server.

### 7.2 Required Compose Configuration for Automated CD
Automated deployments reuse the existing `event-platform-prod` stack and never regenerate or overwrite `docker-compose.local.yml`, `.env*`, TLS certificates, or volumes.

To support dynamic SHA tags and digest pinning without hardcoding `:latest`, the target server's Compose configuration (`docker-compose.local.yml`) must configure all application services (`api`, `worker`, `scheduler`, `migrate`, `doctor`) using the shared `x-app` anchor:

```yaml
x-app: &app
  image: tqhung0105/fcajdn-page:${IMAGE_TAG:-latest}
```

During deployment, `deploy.yml` exports `IMAGE_TAG=<sha12>@sha256:<digest>` (and `APP_IMAGE=tqhung0105/fcajdn-page:<sha12>@sha256:<digest>` for `deploy/docker-compose.prod.yml` compatibility) and validates via `docker compose --profile tools config --format json` that every application service resolves to the exact target digest before modifying any containers. If a Compose file still hardcodes `:latest`, deployment fails closed before touching the stack.

*Note for standalone package transition:* Before enabling automated CD against a host initialized with an older standalone package that hardcoded `image: tqhung0105/fcajdn-page:latest`, update `x-app.image` in the host's `docker-compose.local.yml` (and the standalone package template in the subsequent packaging phase) to `tqhung0105/fcajdn-page:${IMAGE_TAG:-latest}`.

## 8. Subsequent Automated Deployment Flow

All deployment steps execute inline as named Bash steps in `.github/workflows/deploy.yml`:

1. **Validate deployment environment:** Validate inputs/digests, Docker Engine, Docker Compose v2, `DEPLOY_DIR`, `COMPOSE_FILE`, optional `ENV_FILE`, storage mode, and retention count.
2. **Resolve current deployment state:** Load current recorded state (or container fallback) and verify an older queued run cannot overwrite a newer deployed commit.
3. **Authenticate to Docker Hub:** If `DOCKERHUB_PULL_USERNAME`/`DOCKERHUB_PULL_TOKEN` are set, authenticate into an isolated temporary `DOCKER_CONFIG` directory.
4. **Pull and verify application image:** Pull `tqhung0105/fcajdn-page@<digest>`, verify `RepoDigests` and `org.opencontainers.image.revision`, tag `<sha12>`, and verify Compose service image resolution.
5. **Check pending migrations:** Start `postgres` (and `minio` if stopped) without recreating healthy infrastructure containers; build the proxy image first when `deploy/nginx` changed, then run `proxy-certs` (idempotent; a renewal makes step "Reload reverse proxy" recreate the proxies after the app services); check `seaql_migrations` for pending non-backward-compatible migrations (`M1..M5`, `m20261401..m20261402`, curated Phase 1/2) and fail closed unless `maintenance=true`. On rollback, verify already-applied incompatible migrations are absent from the database before proceeding.
6. **Prepare maintenance mode:** When `maintenance=true`, stop `api`, `worker`, and `scheduler`, verify zero running app containers, and poll `pg_stat_activity` until zero `app_runtime`/`app_queue` sessions remain.
7. **Create and verify database backup:** When `public.events` exists and either `maintenance=true` or `BACKUP_BEFORE_DEPLOY` is not `false` (default), create a `pg_dump -Fc` backup in `${DEPLOY_DIR}/deploy/backups`, verify non-empty TOC containing `TABLE public events`, write `.sha256`, and run `deploy/m5_gate.sh verify` if required.
8. **Run database migrations:** Run `migrate` (`--pull never`), and initialize `loco_queue.pg_loco_queue` via `worker` on cold databases.
9. **Apply database grants:** Run `db-grants` and replay `deploy/postgres/harden.sql` as `app_owner`, and record the pre-release backup row in `public.backup_runs`.
10. **Run production doctor:** Execute `doctor --environment production` (`--profile tools --pull never`).
11. **Deploy worker and scheduler:** Force-recreate `worker` and `scheduler` (`--no-deps --no-build`) and verify both are running.
12. **Deploy API:** Force-recreate `api` (`--no-deps --no-build --wait`) and run idempotent `task backfill_event_tickets` when `event_tickets` exists.
13. **Reload reverse proxy:** Rebuild `proxy` only when `deploy/nginx/**` changed since the last deploy (or start if absent), and execute `nginx -s reload` on `proxy` (and `minio-proxy` if active).
14. **Verify application readiness:** Verify `api` and `proxy` loopback `/_readiness` return `200`, and `worker`/`scheduler` remain running.
15. **Run smoke tests:** Execute `deploy/smoke.sh` against `DEPLOY_BASE_URL` or the proxy's local HTTPS port.
16. **Record deployment state:** Atomically write `${DEPLOY_DIR}/.deploy-state/production.json`.
17. **Clean up old images:** Remove obsolete `tqhung0105/fcajdn-page` tags/digests while preserving running container images, `:latest`, and at least `DEPLOY_KEEP_IMAGES` (minimum 3: current + 2 previous) distinct image IDs. Never prune volumes or infrastructure images.
18. **Clean up registry credentials (`if: always()`):** Run `docker logout` and delete the temporary `DOCKER_CONFIG` directory.

## 9. Database Migration and Maintenance Behavior

- **Online releases:** Strictly additive, backward-compatible migrations run automatically on merge to `main`.
- **Maintenance releases (`maintenance=true`):** Required for non-backward-compatible migrations (`m20261301..m20261305`, `m20261401..m20261402`, `m20261120_123145_curated_registration_phase1`, `m20261122_141653_curated_registration_phase2_contract`) and recommended for v1.5+ enum/policy cutovers (`docs/runbooks/release.md` §2). Automatic pushes to `main` fail closed at step 5 (`Check pending migrations`) before stopping containers or altering schema; operators then dispatch the workflow manually with `maintenance=true`.

## 10. Deployment State Management

Persistent state is stored on the production server at `${DEPLOY_DIR}/.deploy-state/production.json` (mode `0600` in a `0700` directory, strictly outside `GITHUB_WORKSPACE`):

```json
{
  "commit_sha": "<40-char commit SHA>",
  "image_tag": "<12-char commit tag>",
  "image_digest": "sha256:<64-hex>",
  "image_ref": "tqhung0105/fcajdn-page:<sha12>@sha256:<64-hex>",
  "previous_image_ref": "tqhung0105/fcajdn-page:<prev12>@sha256:<64-hex>",
  "retained_images": ["..."],
  "deployed_at": "YYYY-MM-DDTHH:MM:SSZ",
  "run_id": "<github_run_id>"
}
```

- **Atomic writes:** Written to a temporary file inside `.deploy-state/`, validated as valid JSON with required fields, and atomically promoted via `mv -f`.
- **Failure isolation:** Only runs after readiness probes and smoke tests pass. Failed deployments leave the previous state file untouched, ensuring the next `plan` diffs accumulated changes from the last successful commit.
- **First deployment:** Missing state file is handled as an initial deployment (`last=""`), triggering a full deploy and initializing `production.json`.
- **Concurrency & ordering:** Workflow concurrency `deploy-production` (`cancel-in-progress: false`) prevents parallel deployments and never cancels an active rollout. Both `plan` and `deploy` block older queued commits from overwriting a newer deployed commit.
- **Missing state recovery:** If `production.json` is missing or corrupted after prior CI deploys, `plan` inspects the running `api` container's `org.opencontainers.image.revision` label (when reachable on `origin/main`) to recover the active commit SHA; otherwise `plan` falls back to deploying `main` (or an operator can run `workflow_dispatch` with `force=true`) to re-create `production.json`.

## 11. Rollback Procedures and Failure Handling

### 11.1 Code-Only Rollback
1. Open **Actions → Deploy → Run workflow** on branch `main`.
2. Set `ref` to the target previous commit SHA (`force` is not required for ancestor rollbacks).
3. `plan` marks `is_rollback=true` and `publish_latest=false`.
4. `build` reuses the existing immutable `<sha12>` image from Docker Hub (or builds from `ref` if absent) **without modifying `:latest`**.
5. `deploy` pulls the exact digest, verifies migration compatibility, rolls `worker`/`scheduler`/`api`, reloads `proxy`, runs readiness/smoke tests, and updates `production.json`.

Local image retention preserves at least the current and two previous application images (`DEPLOY_KEEP_IMAGES >= 3`).

### 11.2 Incompatible Schema Rollback
Rolling back application containers **does not** revert PostgreSQL migrations (`SeaORM` migrations are forward-only). If an incompatible cutover migration (`m20261301..m20261305`, `m20261401..m20261402`, `m20261501..m20261502`, or curated Phase 1/2) has already been applied, `deploy` fails closed and refuses to start the older binary.

Recovery procedure:
1. Keep `api`, `worker`, and `scheduler` stopped.
2. Restore the verified pre-migration `.dump` from `${DEPLOY_DIR}/deploy/backups/` (verify `.sha256` first) per [`docs/runbooks/db-restore.md`](./runbooks/db-restore.md).
3. Re-run **Actions → Deploy → Run workflow** with `ref = <previous good SHA>`.

### 11.3 Failed Deployments
- Inspect the failed step in the GitHub Actions job log for `deploy`.
- Pre-migration failures leave running containers and `production.json` untouched.
- Post-migration or readiness failures stop before `Record deployment state`, so the next push includes all unshipped commits and `docker compose --project-directory "$DEPLOY_DIR" -f "$COMPOSE_FILE" logs` provides container diagnostics.

## 12. Security Controls

- **Trusted branch & PR isolation:** `deploy.yml` triggers only on `push` to `main` and `workflow_dispatch` restricted to `refs/heads/main`. Pull requests run exclusively on `ubuntu-latest` in `ci.yaml` and never reach the self-hosted runner.
- **Environment protection (not runner labels):** Runner labels (`[self-hosted, linux, production]`) only route jobs and are not a security boundary. Configure GitHub Environment `production` to allow deployments only from `main` (plus optional required reviewers), and enforce branch protection + `CODEOWNERS` review on `.github/workflows/` and `deploy/ci/`.
- **Minimal permissions & pinned actions:** Workflows declare `permissions: { contents: read }`; all third-party `uses:` actions are pinned to 40-character commit SHAs with `persist-credentials: false`.
- **Credential separation & zero exposure:** `DOCKERHUB_TOKEN` (push) is restricted to `build` on `ubuntu-latest`; `deploy` uses optional read-only `DOCKERHUB_PULL_USERNAME`/`DOCKERHUB_PULL_TOKEN` inside an ephemeral `DOCKER_CONFIG` directory removed on exit (`if: always()`). Application and database secrets stay strictly on the server inside `$DEPLOY_DIR` and are never baked into images, build args, or logs.
- **Input validation & fail-fast:** All workflow inputs and variables pass through `env:`, undergo strict format/path validation, and execute under `set -euo pipefail`.
- **Digest pinning & binary hardening:** Production deployments resolve images by immutable `sha256` digest rather than mutable `:latest`. [`Dockerfile`](../Dockerfile) strips debug symbols, remaps build paths, omits dev/test configs and source files, disables source maps, and publishes with `provenance: false` / `sbom: false`; configure `tqhung0105/fcajdn-page` as a private Docker Hub repository to restrict image pulls.
