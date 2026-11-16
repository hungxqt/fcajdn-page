# Phase 6 checkpoint: Production Readiness (v1.3 + Phase 6 Remediation Implemented 2026-11-15; Phase 6 Acceptance = Pending)

Read this first, then `PLAN.md` (decisions P1–P11), `verification-notes.md` (`## ws-A` .. `## 10. Post-ce151f1 v1.3 Remediation & Verification Log`), `REPORT.md`, and `review-a.md`..`review-c.md`. Everything another agent needs to continue is here.

## 1. Status

| Step | Where | Review | State |
|---|---|---|---|
| Plan | `main` `39bcc25` | — | done |
| WS-A: image, nginx, prod compose, DB roles, release/smoke | `main` `f27fefc` → `b72b283` | `review-a.md`: **APPROVED** | done (`--maintenance` + `deploy/m5_gate.sh` added post-`ce151f1`) |
| WS-B: backup/restore drill, JSON logs, monitoring, runbooks | `main` `83029f2` → `800e0ec` | `review-b.md`: **APPROVED** (re-review of `800e0ec`) | done (`queries.sql` Query 6/8 incl. V38 `completed`+`pending`, `restore.sh` `0\|0\|0\|0`, runbooks reconciled) |
| WS-C: k6 load test, `cargo audit`/`deny`, header and CORS checks | `main` `df4b2e0` → `49badaa` (+ n1) | `review-c.md`: **APPROVED** (re-review of `49badaa`) | done (5-scenario v1.3 k6 rerun + `docs/load-test-report.md`, `cargo audit`/`deny` on 526 crates) |
| WS-D: Opus security review, then fixes | `main` `034f89f` (`docs/security-review.md`) | baseline 0 HIGH, 4 MEDIUM; post-remediation 0 HIGH, 0 MEDIUM | done (v1.3 delta + `V52`/`F01..F12` synced) |
| Post-`ce151f1` v1.3 Remediation & Local Verification | uncommitted working tree atop `ce151f1` | 3 independent Swarm reviewers (`reviewer-consistency`, `reviewer-functional`, `reviewer-security`): **0 HIGH / 0 MEDIUM** | **Implemented & Locally Verified** (`Phase 6 Acceptance = Pending` until external AWS S3 `V27/V28/V35`, release `V11`, live Compose cutover `V51`, and open `Q47–Q51`/`Q39`/`Q44` are resolved) |

- **Git:** v1.3 Milestone 1–6 + Phase 6 + P6-R + post-`ce151f1` remediation (`BL-01..BL-17`) changes sit uncommitted on `main` atop HEAD `ce151f1` (`wip/phase6-ws-a-review-fixes` ref does not exist).
- **Runtime state:**
  - The dev server (`start --all`) is **stopped**.
  - Production & loadtest Compose stacks (`event-platform-prod`, `event-platform-loadtest`) are **down** (`down -v`, zero leftover containers or volumes; `deploy/backups/` is empty).
  - The dev Compose services (`web-source-postgres-1` on `55432`, `web-source-mailpit-1` on `1025`/`8025`, `web-source-minio-1` on `9000`/`9001`, plus `web-source-minio-init-1` Exited 0) are running healthy.
  - `deploy/.env.prod.local` stays local-only and **git-ignored** (matched by `.gitignore` `.env.*`). Generate secrets with `openssl rand -hex`; `-base64` adds CRLF on Git for Windows and breaks `JWT_SECRET`.
- **Latest Verified Gates After Final Code Edit (2026-11-15):**
  - `cargo fmt --all -- --check`: exit `0`
  - `cargo clippy --workspace --all-targets -- -D warnings`: exit `0` (Windows `x86_64-pc-windows-msvc`: unset `CC`/`CXX` first so `aws-lc-sys` links cleanly with MSVC)
  - `cargo test --lib`: exit `0` — **`153 passed; 0 failed; 1 ignored`** (`services::identity::tests::argon2id_release_timing`, `17.05s`)
  - `cargo test --test mod -- --test-threads=1`: exit `0` — **`442 passed; 0 failed; 0 ignored`** (`442.61s`, incl. `tc_mig_01..07_and_08`, `queue::db_roles::*`, MinIO STS Policy B `V28`, quota/grace/TTL/retention, `role_concurrency::*`, `tc_role_07..09`, `tc_az_04/10`, `tc_sub_09`, `tc_noti_09`, `auth_timing::*`)
  - Slow-PUT timing (`cargo test --test mod requests::submission_files::minio_slow_put_spanning_expiry_and_grace_purge_behavior -- --nocapture --test-threads=1`): exit `0` (`9.05s`), `25 MiB (26214400 bytes) PUT=393ms, complete_upload=40ms (ttl=600s, grace=3600s)` *(MinIO only, not AWS S3)*
  - `cargo test --test e2e -- --test-threads=1`: exit `0` — **`312 passed; 0 failed; 0 ignored`** (`144.00s`)
  - `bash deploy/rehearsals/test_m5_gate_and_release.sh`: exit `0` — `TC-MIG-05 (a..h)` (incl. 3 tamper cases) & `TC-MIG-09` host checks against real PG 17 with **stubbed `docker compose` CLI**
  - Frontend (`frontend/`): `npm run lint` exit `0`, `npm test -- --run` exit `0` (`Test Files 4 passed`, **`24 passed`** in `6.91s`), `npm run build` exit `0` (`1.21s`)
  - PostgreSQL `EXPLAIN (ANALYZE, BUFFERS)`: `ix_event_participations_user_event` (`btree (user_id, event_id, participation_type)`) used via Index Scan (`Planning Time: 3.342 ms`, `Execution Time: 0.034 ms`).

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

## 4. Post-`ce151f1` Remediation & Remaining External/Product Gates (2026-11-15)

Following the documentation review baseline at `ce151f1`, all implementation & automated local verification items in `docs/IMPLEMENTATION_BACKLOG_v1.3.md` (`BL-01..BL-17`) were completed in the uncommitted working tree on `main` and approved (`0 HIGH / 0 MEDIUM`) by the three independent Swarm reviewers (`reviewer-consistency`, `reviewer-functional`, `reviewer-security`).

**Remaining gates before Phase 6 Acceptance can move from Pending to Passed:**
1. **External Infrastructure:** Live AWS S3 staging runs for **V27**, **V28** (Policy B without `s3:ListBucket` on AWS S3), and **V35** (WAN slow PUT spanning expiry), or a written decision confirming MinIO for production.
2. **Release Benchmark (`V11`):** Run `cargo test --release --lib services::identity::tests::argon2id_release_timing -- --ignored` in a release build.
3. **Live Multi-Container Compose Cutover (`V51`):** Capture a live multi-container Compose stop-then-migrate transcript (`deploy/release.sh --maintenance`) against a running older binary (`test_m5_gate_and_release.sh` verified logic & PG-17 host checks with a stubbed `docker compose` CLI).
4. **Open Product / Risk Owner Decisions:** `Q47` (account-wide upload quota), `Q48` (`completed`+`pending` retention), `Q49` (`time` filter semantics), `Q50`+`Q39` (legacy data retention & `V48` / `V50` physical `DROP`), `Q51` (DB audit `V53`), and formal risk-owner acceptance for `Q44` / `ADR-022` / `V26` (`Risk Acceptance Proposed`). Also retain `deploy/.env.prod.local` gitignored.

## 5. How the work was run (for future reference)

- **Windows `aws-lc-sys` linker note:** Unset `CC` and `CXX` (`Remove-Item Env:CC -ErrorAction SilentlyContinue`) before running `cargo build`/`clippy`/`test` on `x86_64-pc-windows-msvc` if MSYS2/GCC is set, otherwise `rust-lld` fails with `undefined symbol: nanosleep64`.

- **Roles:** Opus plans, reviews and integrates; Sonnet workers implement one workstream each; Haiku does cheap conformance checks.
- **Order:** workstreams run one at a time, because there is one test DB, Windows locks the exe, and there is one Docker stack.
- **Agent hygiene:** tell workers to send exactly one final report and leave no background timers. An earlier worker kept re-sending its report from an idle timer and had to be stopped.
- **Usage limits:** the 5-hour limit has stopped both Sonnet and Opus agents. Resume them after the reset; their uncommitted work stays in the tree.
- **Docker Desktop:** bind mounts from the repo path don't work. Use `COPY` into images or inline Compose `configs:`.
- **Ports:** prod stack HTTPS 8443, HTTP 8080, its Mailpit 127.0.0.1:18025. Dev stack Postgres 55432, Mailpit 1025/8025, app 5150.
