# Phase 6 checkpoint: Production Readiness (paused 2026-11-14 at the user's request)

Read this first, then `PLAN.md` (decisions P1–P11), `verification-notes.md` (`## ws-A`) and `review-a.md`. Everything another agent needs to continue is here.

## 1. Status

| Step | Where | Review | State |
|---|---|---|---|
| Plan | `main` `39bcc25` | — | done |
| WS-A: image, nginx, prod compose, DB roles, release/smoke | `main` `f27fefc` → `b72b283` | `review-a.md`: **APPROVED** | done (all A4 + MAJOR-1/2 + m1–m10 verified; m11 deferred to WS-B) |
| WS-B: backup/restore drill, JSON logs, monitoring, runbooks | `main` `83029f2` → `800e0ec` | `review-b.md`: **APPROVED** (re-review of `800e0ec`) | done (2 MAJOR + 14 MINOR fixed; drill + Probe A/B verified) |
| WS-C: k6 load test, `cargo audit`/`deny`, header and CORS checks | `main` `df4b2e0` → `49badaa` (+ n1) | `review-c.md`: **APPROVED** (re-review of `49badaa`) | verified locally (all 3.2 targets pass) |
| WS-D: Opus security review, then fixes | `main` `034f89f` (`docs/security-review.md`) | 0 HIGH, 4 MEDIUM, 9 LOW, 8 INFO | fixes in progress (app worker, then deploy worker) |
| Integration | — | — | not started |

- **Git:** `main` = `origin/main` + 2 commits (`39bcc25`, `f27fefc`), not pushed. `review-a.md` and `review-a.json` were untracked when this was written; the checkpoint commit adds them.
- **Runtime state:**
  - The dev server (`start --all`) is **stopped**.
  - The prod Compose stack is **down** (`down -v`).
  - The dev Compose stack (postgres:55432, mailpit 1025/8025) is still running.
  - Images `event-platform:phase6-a` and `event-platform:39bcc25` exist locally.
  - `deploy/.env.prod.local` exists. It is git-ignored and holds random local secrets. Generate secrets with `openssl rand -hex`; `-base64` adds CRLF on Git for Windows and breaks `JWT_SECRET`.
- **Last green gate (on `f27fefc`):** fmt and clippy clean, 113 unit + 451 integration tests passed (≈390 s).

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

## 3. Open review-a findings and what the WIP branch already contains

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

## 4. Next steps (in order)

1. **Finish the WS-A review fixes** on the WIP branch (`git checkout wip/phase6-ws-a-review-fixes`):
   - review the diff against §3 and complete the missing items;
   - add tests for `src/transport.rs`;
   - stop the dev server, then run the gate (`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, ≈390 s);
   - rebuild the images and re-run the A4 checks from `PLAN.md` / `verification-notes.md` with the new local workflow (`--profile local`), including the MAJOR-1 reproduction: `docker compose … up -d --force-recreate api` must still give 200 through the proxy without a proxy restart;
   - run `deploy/release.sh` once, then `down -v`;
   - squash or rebase the branch into a clean `phase6 ws-A: review fixes …` commit on `main`. Don't keep the "WIP" commit message.
   - Append `### ws-A review fixes` to `verification-notes.md`.
   - Get a short Opus re-check of MAJOR-1 and MAJOR-2.
2. **WS-B** (`PLAN.md` P6–P8 plus the three deferred items in §3): backup/restore scripts with a **local restore drill**, a JSON log check (scheduler subprocesses also print plain `println!` lines that aren't JSON; decide whether to convert them to `tracing`), `deploy/monitoring/queries.sql` + `ops_report` task, runbooks in `docs/runbooks/` (`failed-emails`, `stuck-outbox`, `db-restore`, `release`, `go-live-checklist`).
3. **WS-C** (P9–P10): k6 through Docker (`grafana/k6`, pinned) against the local prod stack; raise `PROXY_*_RATE/BURST` in the local env for the test. Scenarios: reads (p95 < 300 ms), contended registration (p95 < 500 ms, no oversell, 19.3 invariant), publish → fan-out start (< 5 s). Also `cargo audit` / `cargo deny` (these build only with the gnu toolchain; see HANDOFF caveats), header and CORS checks. Write `docs/load-test-report.md`.
4. **WS-D:** an Opus security review against design section 11 and the OWASP API Top 10, written to `docs/security-review.md`. Fix every HIGH and MEDIUM finding with tests.
5. **Integration:**
   - full gate;
   - prod stack from scratch → `release.sh` → smoke;
   - restore-drill evidence;
   - design doc updates: 0.9 (Phase 6 results), 16 status, 18.2 Q8 decided (platform-neutral VM), 18.3 V7 (loco_queue schema) and V11;
   - `REPORT.md`, HANDOFF, commit;
   - push only when the user asks;
   - restart the dev server with `cargo loco start --all` (detached, logs in `target/run/`).

## 5. How the work was run (for the next agent)

- **Roles:** Opus plans, reviews and integrates; Sonnet workers implement one workstream each; Haiku does cheap conformance checks.
- **Order:** workstreams run one at a time, because there is one test DB, Windows locks the exe, and there is one Docker stack.
- **Agent hygiene:** tell workers to send exactly one final report and leave no background timers. An earlier worker kept re-sending its report from an idle timer and had to be stopped.
- **Usage limits:** the 5-hour limit has stopped both Sonnet and Opus agents. Resume them after the reset; their uncommitted work stays in the tree.
- **Docker Desktop:** bind mounts from the repo path don't work. Use `COPY` into images or inline Compose `configs:`.
- **Ports:** prod stack HTTPS 8443, HTTP 8080, its Mailpit 127.0.0.1:18025. Dev stack Postgres 55432, Mailpit 1025/8025, app 5150.
