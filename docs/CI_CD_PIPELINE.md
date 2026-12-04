# CI/CD Pipeline Design

Status: implemented (`.github/workflows/ci.yaml`, `.github/workflows/deploy.yml`, `deploy/ci/`).
Target: one production EC2 host `fcaj-dn` (`i-0f0da11782d288ea6`, ap-southeast-1, Amazon Linux 2023, x86_64)
running the Docker Compose stack from `deploy/docker-compose.prod.yml`.

## 1. Goals and rules

| # | Rule |
|---|------|
| G1 | Every push to `main` runs the full CI (fmt, clippy, full test suite, frontend lint/test/build, audit, image scan). PRs targeting `main` run the full applicable test suite; PRs to other branches run Rust unit tests only (§3.1). |
| G2 | **Build + deploy happen only when backend or frontend source changed** since the last successful deploy (§3). Docs, tests, CI and deploy-script-only pushes never build or deploy. |
| G3 | Nothing deploys unless CI for that exact commit is green. |
| G4 | No long-lived cloud credentials in GitHub; no SSH keys in CI; no inbound SSH needed on the host. |
| G5 | The server never gets source code; it only receives a compiled image + `deploy/` runtime scripts (same contract as `deploy/remote-deploy.sh`). |
| G6 | Reuse `deploy/release.sh` unchanged: migrations, grant hardening, `doctor`, rolling restart and smoke tests stay in one place for manual and automated releases. |
| G7 | One deploy at a time; rollbacks are one click. |

## 2. Architecture

```mermaid
flowchart LR
  dev[pull request] --> ci[CI workflow<br/>fmt · clippy · tests · frontend · audit]
  ci -- "merge to main<br/>(push, CI not repeated)" --> plan
  subgraph deploy.yml
    plan[plan<br/>diff vs last deployed SHA] -- "src changed" --> build
    plan -. "no src change" .-> stop((stop))
    build[build<br/>docker buildx → ECR] --> dep
    dep[deploy<br/>env: production] --> rec[record SHA<br/>SSM Parameter]
  end
  build -- push --> ecr[(ECR<br/>fcaj-dn/event-platform)]
  dep -- "bundle deploy/" --> s3[(S3<br/>fcaj-dn-cicd-…)]
  dep -- "SSM Run Command" --> ec2
  subgraph ec2[EC2 fcaj-dn]
    agent[SSM agent] --> apply[deploy/ci/ec2-apply.sh]
    apply -- pull --> ecr
    apply --> rel[deploy/release.sh --no-build]
    rel --> stack[compose: proxy · api · worker · postgres]
  end
  s3 --> apply
```

### 2.1 Stages

| Stage | Where | What | AWS identity |
|-------|-------|------|--------------|
| **CI** (`ci.yaml`) | GitHub runner | `changes` (classifies a PR's files, §3.1), then fmt, clippy, library unit tests on non-main PRs or the full `Test` job (`cargo test --workspace`) with Postgres/Mailpit/MinIO on main PRs and pushes, frontend lint/test/build (`npm ci --ignore-scripts`), `cargo audit`/`cargo deny`, and `container-security` Trivy image scan on main PRs and pushes; third-party `uses:` pinned to 40-char SHAs with `persist-credentials: false` (plus Dependabot) | none |
| **plan** | GitHub runner | resolve target commit (must be on `main`), read last deployed SHA from SSM Parameter Store, run `deploy/ci/deploy-paths.sh` | `fcaj-dn-gha-build` (OIDC, `ref:refs/heads/main`) |
| **build** | GitHub runner | `docker buildx` the existing multi-stage `Dockerfile` for `linux/amd64`, push `…/fcaj-dn/event-platform:<sha12>`; skipped if the tag already exists (re-runs, rollbacks) | `fcaj-dn-gha-build` |
| **deploy** | GitHub runner → EC2 | tar `deploy/` runtime files → S3, `ssm send-command` → host runs `deploy/ci/ec2-apply.sh` as `ec2-user`; full host log streamed back from S3 | `fcaj-dn-gha-deploy` (OIDC, `environment:production` only) |
| **record** | GitHub runner | write the deployed full SHA to `/fcaj-dn/prod/deployed-sha` | `fcaj-dn-gha-deploy` |

On the host, `ec2-apply.sh` logs in to ECR with the instance role, pulls the image, retags it
`event-platform:<sha12>`, logs out, runs `deploy/release.sh --no-build --image-tag <sha12>` and keeps the
3 most recent app images for rollback.

## 3. Change detection ("only backend + frontend source")

The `deploy` decision diffs **target commit vs. last successfully deployed commit** (not just the
last push). That way a batch of pushes, a failed deploy, or a CI run that finished out of order can't
silently drop a change.

| Triggers build + deploy | Never triggers on its own |
|---|---|
| `src/**`, `migration/**` | `docs/**`, `*.md` |
| `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `.cargo/config.toml` | `tests/**`, `tests_e2e/**`, `**/__tests__/**`, `*.test.ts(x)`, `*.spec.ts(x)` |
| `config/production.yaml`, `Dockerfile`, `.dockerignore` | `.github/**`, `deploy/**`, `examples/**` |
| `frontend/src/**`, `frontend/public/**`, `frontend/index.html` | `config/development.yaml`, `config/test*.yaml` |
| `frontend/package.json`, `package-lock.json`, `vite.config.ts`, `tsconfig*.json` | `frontend/eslint.config.js` |

Build manifests, the Dockerfile and `config/production.yaml` count as backend/frontend source because
they change the shipped image. The list lives in one place: `deploy/ci/deploy-paths.sh`.

### 3.1 CI path filtering (pull requests only)

`ci.yaml` starts with a `changes` job. On a pull request it lists the PR's files through the GitHub API
and runs `deploy/ci/ci-paths.sh`, which turns three job groups on or off. The jobs then use
`needs: changes` and `if: needs.changes.outputs.<group> == 'true'`. A job skipped this way is reported
as skipped, which counts as passed for required status checks (unlike a workflow-level `paths:` filter,
which would leave required checks pending forever).

| Group | Jobs | Runs when the PR changes |
|---|---|---|
| `rust` | Format, Clippy, Unit tests or Test (full suite), Dependency audit | `src/**`, `migration/**`, `tests/**`, `tests_e2e/**`, `examples/**`, `config/**`, Cargo manifests/lock, `rust-toolchain.toml`, `.cargo/**`, `deny.toml`; the deploy files the Rust tests read (`deploy/postgres/**`, `deploy/nginx/**`, `deploy/monitoring/**`, `deploy/docker-compose.prod.yml`, `deploy/.env.prod.example`); and the frontend build-contract files the Rust e2e tests read (`frontend/index.html`, `package.json`, `tsconfig*.json`, `vite.config.ts`) |
| `frontend` | Frontend lint, test, build | anything under `frontend/**` |
| `image` | Container security scan (Docker build + Trivy), on PRs targeting `main` and pushes to `main` | what ends up in the production image: the same list as the deploy decision in §3 (kept identical by `deploy/ci/test-ci-paths.sh`), plus `.trivyignore.yaml` |

PRs to integration and other non-main branches run `cargo test --workspace --lib` without database or object-storage services. This keeps quick feedback on Rust unit tests while deferring the 314-test `tests_e2e` target and the 660-test database-backed `tests/mod.rs` suite until a PR targets `main` or CI runs on `main`. PRs targeting `main` run the complete workspace suite with Postgres, Mailpit and MinIO. The production image build and Trivy scan are also deferred to main-targeting PRs and pushes to `main`; the production merge/deploy gate therefore retains both checks.

Rules that keep this safe:
- **CI runs on pull requests only**; a merge to `main` is deployed without re-running it, so branch protection must require the PR checks (a PR into `main` runs the full suite and the image scan).
- **Fail closed**: an empty or unreadable file list, 3000 or more files, or any path that is not classified runs everything. Only docs, agent notes, `deploy/` tooling CI does not exercise, and `deploy.yml` can leave groups off.
- Editing `.github/workflows/ci.yaml` or the classifier itself switches no job group on; the `changes` job still runs the classifier self-test on every PR.
- The classifier has a self-test (`deploy/ci/test-ci-paths.sh`) that runs in the `changes` job on every PR, including a parity check against `deploy/ci/deploy-paths.sh`.
- Dependency audit only runs on Rust changes in a PR; new advisories on untouched dependencies are only caught by the next PR that changes Rust (CI does not run on `main`).

Typical effect: a frontend-only change runs Frontend; a backend Rust PR to an integration branch runs Format, Clippy, Unit tests and Dependency audit; a PR to `main` runs the full applicable suite and image scan. Docs-only PRs run no build jobs.

Additional guards in `plan`:
- target older than the deployed commit (a later run already shipped it) → skip;
- unknown/empty last SHA → full deploy;
- the target must be reachable from `main`.

Changes to `deploy/` are synced to the host on the next app deploy. On each CI deploy,
`deploy/ci/ec2-apply.sh` builds the proxy image on EC2 from the synced `deploy/nginx` before calling
`deploy/release.sh --no-build`. The release reuses the existing custom Postgres image and still
replays the synced `deploy/postgres/harden.sql`. With MinIO storage, the release runs the
`minio-init` Compose service again.

## 4. Triggers

| Trigger | Behaviour |
|---|---|
| A `push` to `main` (a merged pull request) | plan → (build → deploy) if §3 matches. CI is **not** run again on `main`; the pull request's checks are the gate, so keep branch protection requiring them and an up-to-date branch |
| Pull request runs | CI only; the Deploy workflow does nothing |
| **Actions → Deploy → Run workflow** (`workflow_dispatch`, `main` only) | `ref` = commit to deploy (empty = `main` HEAD). Older commit = **rollback** (always deploys). `maintenance` = `release.sh --maintenance`. `force` = deploy even with no source change. |

Concurrency group `deploy-production` serializes deploys and never cancels a running one.

## 5. Security model

- **GitHub → AWS via OIDC only.** Two roles, both trusted only for `hungxqt/fcajdn-page`
  (immutable-ID subject `repo:hungxqt@75252773/fcajdn-page@1456616273:…` and the plain form):
  - `fcaj-dn-gha-build`: `ref:refs/heads/main` → ECR push to one repository, read one SSM parameter.
  - `fcaj-dn-gha-deploy`: `environment:production` → `ssm:SendCommand` limited to the one instance
    and `AWS-RunShellScript`, put/delete `bundles/*`, read `ssm-output/*`, read/write one parameter.
- **GitHub environment `production`**: deployments allowed only from `main`. Add required reviewers
  there if a human approval gate is wanted later; the workflow needs no change.
- **EC2 instance role `fcaj-dn-ec2-role`** (profile `fcaj-dn-ec2-profile`): `AmazonSSMManagedInstanceCore`,
  ECR pull from the one repository, `s3:GetObject bundles/*`, `s3:PutObject ssm-output/*`.
  IMDSv2 is required on the instance.
- **No secrets in CI.** App secrets stay in `deploy/.env.prod` on the host; the bundle never carries
  `.env*`, backups or M5 artifacts. ECR login on the host is logged out right after the pull.
- **ECR**: immutable tags, scan on push, AES-256; lifecycle keeps 20 images, drops untagged after 1 day.
- **S3 `fcaj-dn-cicd-493499579600`**: public access blocked, SSE-S3, TLS-only bucket policy,
  objects expire after 30 days; bundles are deleted after each run.
- Port 22 on the security group is no longer needed by CI/CD (manual `remote-deploy.sh` still uses it).

## 6. Configuration inventory

GitHub repository variables (no secrets are required):

| Variable | Value |
|---|---|
| `AWS_REGION` | `ap-southeast-1` |
| `AWS_BUILD_ROLE_ARN` | `arn:aws:iam::493499579600:role/fcaj-dn-gha-build` |
| `AWS_DEPLOY_ROLE_ARN` | `arn:aws:iam::493499579600:role/fcaj-dn-gha-deploy` |
| `ECR_REPOSITORY` | `fcaj-dn/event-platform` |
| `DEPLOYED_SHA_PARAM` | `/fcaj-dn/prod/deployed-sha` |
| `ARTIFACT_BUCKET` | `fcaj-dn-cicd-493499579600` |
| `EC2_INSTANCE_ID` | `i-0f0da11782d288ea6` |
| `DEPLOY_USER` / `DEPLOY_REMOTE_DIR` / `DEPLOY_ENV_FILE` | `ec2-user` / `fcajdn-page` / `deploy/.env.prod` |
| `DEPLOY_STORAGE_PROVIDER` *(optional)* | `minio` or `s3`; unset = `STORAGE_PROVIDER` from the host env file |
| `DEPLOY_BASE_URL` *(optional)* | smoke-test base URL; unset = `release.sh` probes localhost |
| `PUBLIC_URL` *(optional)* | shown as the environment URL in GitHub |

AWS resources (all tagged `project=fcaj-dn`): ECR repo, S3 bucket, SSM parameter, IAM roles
`fcaj-dn-ec2-role`, `fcaj-dn-gha-build`, `fcaj-dn-gha-deploy`, instance profile `fcaj-dn-ec2-profile`,
existing OIDC provider `token.actions.githubusercontent.com`.

## 7. Operations

**Normal release**: merge to `main`. CI runs, and if source changed, the image is built and deployed.
Track it in Actions → Deploy; the job summary shows the plan and the deployed SHA.

**Migration needing stop-then-migrate**: the automatic run fails safely in `release.sh` (it refuses
non-backward-compatible migrations without `--maintenance`). Re-run with
Actions → Deploy → Run workflow, `maintenance = true`. See `docs/runbooks/release.md` §2.

**Curated-registration release (Phase 1 wipe + Phase 2 contraction):** merging it to `main` auto-triggers this workflow, and `release.sh` fails closed for `m20261120_123145_curated_registration_phase1` and `m20261122_141653_curated_registration_phase2_contract` without `--maintenance` (expected red run, nothing is stopped or migrated). The production cutover is manual with `maintenance = true` after a verified backup, with `EVENT_DATA_WIPE_CONFIRM=yes` set in the host env file for that one release: `docs/runbooks/release.md` §4 and `docs/improvements/curated-registration/release-checklist.md`. Rollback is restore from backup; down migrations are forward-only.

**Rollback (code only)**: Run workflow with `ref = <previous good SHA>`. The app image is reused
from ECR when available, and EC2 builds the proxy from that ref's synced files. Schema rollbacks
still follow `docs/runbooks/release.md` §3.2.

**Infra image changes**: Use `deploy/remote-deploy.sh --with-infra` from a workstation for changes
that require rebuilding the custom Postgres image. The flag builds and transfers both the
Postgres and proxy images, so it also ships a rebuilt proxy when deploying nginx changes through
the manual path.

**Direct operator SSH access (`fcaj-dn` host, env updates & live inspection):**
```bash
ssh -i fcaj-dn.pem ec2-user@54.255.227.0
```
- `fcaj-dn.pem` stays local only (`*.pem` is excluded by `.gitignore`, never committed).
- Production Compose directory on the host: `~/fcajdn-page`
- Production environment file on the host: `~/fcajdn-page/deploy/.env.prod` (keep permissions `0600`, use strict `KEY=VALUE` lines with no spaces around `=`, and copy a timestamped `0600` backup to `~/fcajdn-page/deploy/backups/` before editing).
- Live stack check over SSH: `cd ~/fcajdn-page && docker ps --format 'table {{.Names}}\t{{.Image}}\t{{.Status}}'`
- This same host/key pair is used by manual [`deploy/remote-deploy.sh`](../deploy/remote-deploy.sh) (via flags or git-ignored `deploy/.env.remote.local`) and remote backups ([`deploy/backup-app.ps1`](../deploy/backup-app.ps1), [`deploy/backup-app.sh`](../deploy/backup-app.sh)).

**Debugging a failed deploy**: the job log has the full host stdout/stderr. The raw output is also in
`s3://fcaj-dn-cicd-493499579600/ssm-output/<command-id>/` and in Systems Manager → Run Command history.

**SSM agent offline** (the deploy preflight fails): check the instance still has `fcaj-dn-ec2-profile`,
then `sudo systemctl restart amazon-ssm-agent` on the host.

## 8. Known limits / follow-ups

- Rust release builds start cold on each GitHub runner, because the Dockerfile's cargo cache mounts are not
  persisted. The frontend and dependency layers are cached via the `gha` cache. If build time matters,
  add `reproducible-containers/buildkit-cache-dance` or a self-hosted/larger runner.
- A deploy restarts containers on a single host. It is zero-downtime only for backward-compatible migrations,
  same as manual `release.sh`.
- CI deploys rely on a prebuilt custom Postgres image (§7).

## 9. Release Image Hardening & Registry Publishing

The production image built by [`Dockerfile`](../Dockerfile) already isolates build sources from the final `debian:12-slim` runtime image (`src/`, `migration/`, `tests/`, `.git/`, and dev/test configs stay out of the shipped container) and compiles the React SPA with `sourcemap: false` in [`frontend/vite.config.ts`](../frontend/vite.config.ts).

To minimize binary inspection surface when publishing images to container registries:

- **Rust release profile** ([`Cargo.toml`](../Cargo.toml)): `[profile.release]` enables `strip = "symbols"`, `lto = "thin"`, and `codegen-units = 1`, shrinking `/usr/app/event_platform-cli` (`61.6 MB` -> `41.6 MB`). Default `panic = "unwind"` is intentionally retained because [`config/production.yaml`](../config/production.yaml) enables `catch_panic`.
- **Path remapping** ([`Dockerfile`](../Dockerfile)): the `chef` stage sets `RUSTFLAGS="--remap-path-prefix=/usr/src=. --remap-path-prefix=/usr/local/cargo=cargo"` before `cargo chef cook --release` and `cargo build --release`, removing container build paths from the binary.
- **No public build attestations**: CI (`.github/workflows/deploy.yml`, `.github/workflows/ci.yaml`) and manual release builds pass `--provenance=false` (and locally `--sbom=false`) so OCI indexes do not publish dependency/build provenance attestations.
- **Registry access control vs. binary hardening**: Production deploys should pull from a **private registry** (such as AWS ECR or a private Docker Hub/GHCR repository) because browser JS bundles and compiled Rust string literals/assets can still be inspected by anyone permitted to `docker pull` a public image. When pushing hardened local builds to Docker Hub manually (for example `tqhung0105/fcajdn-page:0.1.0`), use `docker buildx build --provenance=false --sbom=false` and configure repository visibility as Private in Docker Hub unless public distribution is intended.
