# Phase 6 checkpoint: Production Readiness (v1.3 + P6-R Closeout complete 2026-11-15)

Read this first, then `PLAN.md` (decisions P1–P11), `verification-notes.md` (`## ws-A` .. `## Final Closeout (v1.3 + P6-R)`), `REPORT.md`, and `review-a.md`..`review-c.md`. Everything another agent needs to continue is here.

## 1. Status

| Step | Where | Review | State |
|---|---|---|---|
| Plan | `main` `39bcc25` | — | done |
| WS-A: image, nginx, prod compose, DB roles, release/smoke | `main` `f27fefc` → `b72b283` | `review-a.md`: **APPROVED** | done (all A4 + MAJOR-1/2 + m1–m10 verified; extended `smoke.sh` 1–10 + `harden.sql` live verified) |
| WS-B: backup/restore drill, JSON logs, monitoring, runbooks | `main` `83029f2` → `800e0ec` | `review-b.md`: **APPROVED** (re-review of `800e0ec`) | done (`queries.sql` Query 6/8, `restore.sh` `0\|0\|0\|0`, runbooks reconciled for v1.3/S3) |
| WS-C: k6 load test, `cargo audit`/`deny`, header and CORS checks | `main` `df4b2e0` → `49badaa` (+ n1) | `review-c.md`: **APPROVED** (re-review of `49badaa`) | done (5-scenario v1.3 k6 rerun + `docs/load-test-report.md`, `cargo audit`/`deny` on 526 crates) |
| WS-D: Opus security review, then fixes | `main` `034f89f` (`docs/security-review.md`) | baseline 0 HIGH, 4 MEDIUM; v1.3 delta 0 HIGH, 0 MEDIUM | done (v1.3 + P6-R Security Delta Review & live checks complete) |
| Integration & Closeout (v1.3 + P6-R) | working tree (`3a495eb` + v1.3/Phase 6) | Wave 1–3 verified | **done** (Dockerfile SPA, CI Postgres+Mailpit+MinIO, 7/7 live MinIO suite, `harden.sql` + `queries.sql`, 10-check `smoke.sh`, 5-scenario k6 rerun, restore drill, full `docs/*` & `.agents/*` sync) |

- **Git:** v1.3 Milestone 1–5 + Phase 6 + P6-R closeout changes are in the local working tree (`3a495eb` + uncommitted closeout work; `wip/phase6-ws-a-review-fixes` ref does not exist).
- **Runtime state:**
  - The dev server (`start --all`) is **stopped**.
  - Production & loadtest Compose stacks (`event-platform-prod`, `event-platform-loadtest`) are **down** (`down -v`, zero leftover containers or volumes; `deploy/backups/` is empty).
  - The dev Compose services (`web-source-postgres-1` on `55432`, `web-source-mailpit-1` on `1025`/`8025`, `web-source-minio-1` on `9000`/`9001`, plus `web-source-minio-init-1` Exited 0) are running with healthy status and empty `event-platform-dev` / `event-platform-test` buckets.
  - Image `event-platform:3a495eb` (v1.3 with `frontend/dist`) was built and verified locally.
  - `deploy/.env.prod.local` stays local-only and **git-ignored** (matched by `.gitignore` `.env.*`). Generate secrets with `openssl rand -hex`; `-base64` adds CRLF on Git for Windows and breaks `JWT_SECRET`.
- **Last green gates (v1.3 + P6-R Closeout, 2026-11-15):**
  - `cargo fmt --all -- --check`: exit 0
  - `cargo clippy --all-targets -- -D warnings`: exit 0 (note: on Windows `x86_64-pc-windows-msvc`, unset `CC`/`CXX` first so `aws-lc-sys` links cleanly with MSVC)
  - Rust `cargo test --workspace`: **863 passed; 0 failed; 1 ignored** (`147` lib unit / `1` ignored `argon2id_release_timing`, `404` integration including `7/7` live-MinIO `submission_files` tests, `312` E2E)
  - Frontend (`frontend/`): `npm run lint` clean, `npm test` (`4` files, `13` passed), `npm run build` clean (`frontend/dist/` ignored by `frontend/.gitignore`)
  - Security & Schema: `cargo audit` (526 crates / 1,509 advisories, 0 vulns, 1 allowed warning `RUSTSEC-2024-0449`), `cargo deny check` (`advisories ok, bans ok, licenses ok, sources ok`), `docker compose config --quiet` (dev + prod `--profile local`), `deploy/monitoring/queries.sql` (`ON_ERROR_STOP=1` on `event_platform_development` with 11 migrations: 0 drift, all 5 Query 8 invariants 0)
  - Live prod drills: `release.sh --local`, 10-check `smoke.sh` (check 11 skipped on dummy `STORAGE_ENDPOINT`), `app_runtime` `permission denied` check (`DELETE speaker_submission_files`, `INSERT speaker_applications`), `backup.sh` + `restore.sh` (`0|0|0|0`, `RESTORE DRILL PASSED` in 15s), 5-scenario k6 suite (`LOADTEST SUITE PASSED`, `25|25|5|5|60|0|0|0`, `ops_report` `healthy: true`), clean `down -v`.

## 2. What WS-A built (`f27fefc`)

- **Root files:**
  - `Dockerfile`: multi-stage, `cargo build --release --locked`, `debian:bookworm-slim`, non-root. Image size 169 MB; cold build about 6.5 min.
  - `.dockerignore`, `.gitattributes` (`*.sh` eol=lf).
- **`deploy/` directory:**
  - `docker-compose.prod.yml` with these services:
    - `proxy`: nginx with TLS 1.2+, a self-signed cert generated at start, HTTP→HTTPS, HSTS, rate limits from design 11.10, health endpoints restricted.
    - `api`: `start`.
    - `worker`: `start --worker --scheduler`, 1 replica.
    - `migrate`: one-off, runs as `app_owner`.
    - `db-grants`, `postgres` (with TLS), `mailpit`.
    - `doctor`: profile `tools`, runs as `app_owner`.
  - `deploy/.env.prod.example`, `deploy/release.sh` (design 14.6), `deploy/smoke.sh`.
  - `deploy/nginx/*`, `deploy/postgres/{roles.sql,harden.sql,10-roles.sh,entrypoint-tls.sh,Dockerfile}`.
- **App changes:**
  - `config/production.yaml`: `remote_ip`, `MAILER_TLS` flag.
  - `src/client_ip.rs` + `Hooks::middlewares`: a debug log of the resolved client IP.
  - `tests/requests/client_ip.rs`.
- **DB roles:**
  - `app_owner`: DDL and migrations.
  - `app_runtime`: DML only. `DELETE` is revoked on `users`, `speaker_applications` and `event_registrations`; `seaql_migrations` is read-only.
  - `app_queue`: owns schema **`loco_queue`**, with `search_path` set to it.
- **V7 finding:** design 18.3 says `app_queue` keeps the queue but gets no `CREATE` on the app schema. That can't work in Loco 1.3.1: boot runs `CREATE INDEX IF NOT EXISTS`, and Postgres needs `CREATE` on the schema even when the index exists. The mitigation is the separate `loco_queue` schema owned by `app_queue`. Record this in design 18.3 at integration.
- **`doctor`:** must run as `app_owner`. Loco's DB check needs the role to own a table.
- **Verified end to end:**
  - smoke over HTTPS: register, mail, verify, login, events;
  - scheduler sweeps logged as JSON;
  - 429 after the burst;
  - forged `X-Forwarded-For` / `X-Real-IP` ignored;
  - the runtime role can't run DDL;
  - `release.sh` succeeds end to end.

## 3. Open review-a findings and what the WIP branch already contains *(Historical baseline — resolved on `main`)*

> All findings below from `review-a` / `bd4ac63` were resolved on `main` (`b72b283` / `a2d2e07`) and superseded by v1.3 + P6-R closeout (§4).

| Finding | Fix wanted | On WIP branch `bd4ac63`? |
|---|---|---|
| **MAJOR-1**: nginx resolves `api` once, so a recreated api gives 502 until the proxy restarts | `resolver` + `zone` + `server … resolve` in the upstream; `release.sh` reloads the proxy after the api restart | nginx part **yes** (`resolver ${PROXY_RESOLVER} valid=10s`, `zone`, `resolve`). Check whether `release.sh` reloads the proxy. **Not verified.** |
| **MAJOR-2**: Mailpit sits on the production path | Mailpit in profile `local` with `required: false`; `MAILER_HOST` required (`:?`); the example env shows SES/587/STARTTLS; the Mailpit step in smoke is opt-in (e.g. `SMOKE_MAILPIT_URL`) | compose part **yes**. Check `.env.prod.example`, `smoke.sh` and the README commands. **Not verified.** |
| `release.sh` recreates postgres on every new commit | Separate infrastructure image tag | **yes** (`INFRA_TAG`) |
| nginx error log records query strings on 429 | Lower the log level | **yes** (`limit_req_log_level info`) |
| `.gitignore` lacks cert, key and dump patterns | Add `*.pem *.key *.crt *.dump *.sql.gz backups/` | in diff, check |
| Image ships `development.yaml` / `test*.yaml` (committed JWT secrets) | Copy only `production.yaml` | Dockerfile changed, check |
| Insecure transport not refused at boot | `src/transport.rs`: production refuses a DB/queue URL without `sslmode=require/verify-*`, or `MAILER_TLS=none`, unless `ALLOW_INSECURE_LOCAL_TRANSPORT=true` (set only in `.env.prod.local`, with a loud warning) | **yes, code written** (`src/transport.rs`, called in `after_context`). **Needs tests and a check that `deploy/.env.prod.local` sets the flag.** |
| Rate limit and health allow-list assume nginx sees the real client IP | Document `set_real_ip_from` / `real_ip_header` for a load balancer | nginx comment **yes**; README / `.env.prod.example` to check |
| `client_ip.rs` hand-rolls middleware insertion | Use Loco `insert_before` if it exists in 1.3.1 | `client_ip.rs` changed, check |
| `smoke.sh` fails when `SMOKE_EMAIL` is set and Mailpit is reachable | Fix | check |
| Base images pinned by tag, not digest | Pin by digest where practical | mailpit digest **yes**; others check |
| API queue pool is 5 (design 13.5 says 2–3) | `API_QUEUE_MAX_CONNECTIONS` default 2 | **yes** |
| Deferred to WS-B | (1) `app_runtime` can't read `loco_queue.pg_loco_queue`, so the monitoring queries need a grant or must run as `app_queue`; (2) the per-database `search_path` isn't in `pg_dump`, so re-run it after restoring into a new database; (3) if `QUEUE_URL` points at `app_owner`, a second queue is silently created in `public`. Document it in the runbook. | — |

## 4. Final Closeout Status (2026-11-15)

All Phase 6 workstreams (WS-A..WS-D), historical `review-a`..`review-c` review fixes, v1.3 M1–M5 integration, and P6-R closeout tasks are **complete** and verified:

1. **Historical WS-A..WS-D work:** Merged into `main` (`b72b283` / `a2d2e07`, `800e0ec`, `49badaa`, `3a495eb`); `wip/phase6-ws-a-review-fixes` was cleaned up.
2. **Wave 1 closeout:** `frontend/.gitignore` (`dist`/`dist/`), `deploy/postgres/harden.sql` (`REVOKE DELETE` on `speaker_submission_files` + M3 freeze on `speaker_applications`/`speaker_profiles`), `deploy/monitoring/queries.sql` (Query 6 `approved_speaker_count_drift` + Query 8 `speaker_submission_files`), `docs/SYSTEM_DESIGN_v1.3_REVIEW.md` historical baseline note, `docs/SYSTEM_DESIGN.md` / `docs/security-review.md` / `docs/runbooks/*` v1.3 + P6-R reconciliation, `deploy/loadtest/*` & `deploy/smoke.sh` extensions, and 7 live-MinIO integration tests (`tests/requests/submission_files.rs`).
3. **Wave 2 & Final Gate closeout:** `.github/workflows/ci.yaml` (`minio` service + `event-platform-test` bucket + `STORAGE_*`), live `release.sh --local` + 10-check `smoke.sh` + live `app_runtime` grant rejection + `backup.sh`/`restore.sh` (`0|0|0|0`) + 5-scenario k6 suite + `docs/load-test-report.md` (2026-11-15), updated `docs/SYSTEM_DESIGN.md` + `docs/security-review.md`, and clean full gate (`863 passed; 0 failed; 1 ignored`, frontend 13/13, `cargo audit`/`deny` clean).
4. **Remaining operator actions before production traffic:** Only environment/infrastructure provisioning steps in `docs/runbooks/go-live-checklist.md` (TLS cert, real S3 bucket ACLs/CORS/IAM, SES sandbox exit + DNS SPF/DKIM/DMARC, VM daemon `userland-proxy: false`, secret injection, `create_admin` CLI bootstrap, and target-VM capacity rerun). Remember `deploy/.env.prod.local` stays gitignored and never commit secrets.

## 5. How the work was run (for future reference)

- **Windows `aws-lc-sys` linker note:** Unset `CC` and `CXX` (`Remove-Item Env:CC -ErrorAction SilentlyContinue`) before running `cargo build`/`clippy`/`test` on `x86_64-pc-windows-msvc` if MSYS2/GCC is set, otherwise `rust-lld` fails with `undefined symbol: nanosleep64`.

- **Roles:** Opus plans, reviews and integrates; Sonnet workers implement one workstream each; Haiku does cheap conformance checks.
- **Order:** workstreams run one at a time, because there is one test DB, Windows locks the exe, and there is one Docker stack.
- **Agent hygiene:** tell workers to send exactly one final report and leave no background timers. An earlier worker kept re-sending its report from an idle timer and had to be stopped.
- **Usage limits:** the 5-hour limit has stopped both Sonnet and Opus agents. Resume them after the reset; their uncommitted work stays in the tree.
- **Docker Desktop:** bind mounts from the repo path don't work. Use `COPY` into images or inline Compose `configs:`.
- **Ports:** prod stack HTTPS 8443, HTTP 8080, its Mailpit 127.0.0.1:18025. Dev stack Postgres 55432, Mailpit 1025/8025, app 5150.
