# Phase 6 Implementation Plan: Production Readiness (repo-side, platform-neutral VM)

## Context

**Source of truth.** `docs/SYSTEM_DESIGN.md` v1.2. Read these sections before working:
- 3.1–3.9 (NFRs and [Target] values: 3.2 latency, 3.9 RPO/RTO)
- 10.10 (monitoring queries and alerts)
- 11 (all security architecture, especially 11.10 rate limiting, 11.12 secrets, 11.13 sensitive logging, 11.14 TLS, 11.15 DB roles, 11.16 dependency security, 11.17 secure configuration)
- 12.5 (recovery)
- 13.1–13.5 (config)
- 14.1–14.8 (deployment model; separate api and worker+scheduler processes; release process 14.6; backup 14.7)
- 16 Phase 6 (acceptance)
- 18.2 (Q8, Q15, Q16)
- 18.3 V7, V11

**Also read.** `AGENTS.md`, `.agents/HANDOFF.md` (all of it), and `.agents/tasks/phase5/REPORT.md`.

**User decisions (2026-11-14):**
- Target: a **platform-neutral VM**. One Docker image plus a production docker-compose (reverse proxy for TLS and per-IP rate limiting; separate `api` and `worker` containers; one-off `migrate`), Postgres, and backup scripts.
- Everything must run and be verified **locally**.
- Scope: all three areas — container/deploy, ops/observability, security/load test.

**What we can't do** without real infrastructure and accounts: a real staging deploy, managed Postgres PITR, SES leaving its sandbox, and DNS records (SPF/DKIM/DMARC). These go into runbook steps and a go-live checklist, marked "operator action".

**Environment.**
- Paths: `<root>` = `C:/cmd-folder/fcaj-sharing/web-source`. PowerShell 7 + Bash. Docker Desktop 4.87 / Compose v5.
- **Known caveat:** bind mounts from the repo path don't work on this Docker Desktop. Put configs and scripts in images with `COPY`, or use Compose `configs:` with inline content.
- Cargo timeouts must be at least 1 200 000 ms. Docker builds of the Rust image may take 10–20 minutes.
- The dev server is running (`start --all`). Stop it before `cargo build` (PID is in `target/run/server.pid`).

**Workflow.** Strictly sequential: WS-A → review → WS-B → review → WS-C → review → WS-D (Opus security review) → fixes → integration.

---

## 0. Decisions

| # | Decision |
|---|---|
| P1 | **Image.** Multi-stage `Dockerfile` at the repo root.<br>• Start from `cargo loco generate deployment docker --environment production`. Adapt it: Rust 1.95 builder; `cargo build --release --locked`; runtime `debian:bookworm-slim`; non-root user; copy only the binary plus `config/`; `ca-certificates`; `HEALTHCHECK`-free (the proxy and compose do health checks).<br>• Templates are embedded with `include_dir!` (design 14.1). Verify this is true for both mailers; if not, copy them in.<br>• Add a `.dockerignore` excluding `target/`, `.git/`, `.agents/`, `docs/`, `tests/`. |
| P2 | **Reverse proxy: nginx** (`limit_req` is built in; Caddy needs a plugin for rate limiting). Generate it with `cargo loco generate deployment nginx` if useful, then adapt.<br>• Rate limits per 11.10: `/api/v1/auth/*` at 10 r/m per IP with burst 5; general API at 300 r/m per IP.<br>• `/_ping`, `/_health`, `/_readiness` are allowed only from the internal network, or are left unexposed.<br>• TLS with a **self-signed cert generated at container start** for local use (a real cert is an operator step), HTTP → HTTPS redirect, HSTS, and `X-Forwarded-For` / `X-Real-IP` forwarded.<br>• Turn on Loco `remote_ip` in production with the matching trusted-proxy source (11.10), and test that the client IP is correct. |
| P3 | **Production compose** (`deploy/docker-compose.prod.yml` + `deploy/.env.prod.example`), all from the one image:<br>• `proxy`: nginx, ports 8443/8080 on the host.<br>• `api`: `start` (server only), with `LOCO_ENV=production`.<br>• `worker`: `start --worker --scheduler`, **1 replica**.<br>• `migrate`: one-off `db migrate`, using the owner role.<br>• `postgres`: postgres:17.<br>• `mailpit`: stands in for SES locally.<br>Secrets come only from an env file that is never committed; `.env.prod.example` holds placeholders only. Production config must boot with **TLS disabled** for local Postgres and Mailpit through env flags (e.g. `MAILER_TLS`, `DATABASE_SSLMODE`) whose production default is **secure**. Record the exact flags. |
| P4 | **DB roles (11.15, V7).** Create `deploy/postgres/roles.sql` (or an init script run as the superuser) with `app_owner` (DDL; migrations), `app_runtime` (DML only, plus sequence usage; optionally revoke `DELETE` on `users`, `speaker_applications`, `event_registrations`), and `app_queue` (owner of `pg_loco_queue`).<br>• `migrate` runs as `app_owner`. `api` and `worker` use `DATABASE_URL` = `app_runtime` and `QUEUE_URL` = `app_queue`.<br>• Verify on the local prod stack that boot works with `app_queue` lacking `CREATE` on the schema after the first creation. If that's impossible, fall back to `app_owner` for `QUEUE_URL` and record the risk (V7).<br>• Grants must cover tables created by later migrations: use default privileges or a post-migrate grant step. |
| P5 | **Release script** `deploy/release.sh` (Bash, run on the VM) following 14.6: build/tag by commit SHA → `migrate` → `doctor --environment production` → restart `worker` → restart `api` → smoke (`deploy/smoke.sh`: `/_readiness` through the proxy, login, event list, register and verify through Mailpit when available). Migrations must stay backward-compatible (expand → migrate → contract); note this in the runbook. |
| P6 | **Backup and restore (3.9, 14.7).** `deploy/backup.sh` (`pg_dump -Fc` with a timestamp, plus retention pruning) and `deploy/restore.sh` (restore into a **separate** database or container, then run the smoke test and the 19.3 reconciliation queries, then the sweeps). A **local restore drill** is mandatory, with its result recorded. Managed PITR is an operator item in the runbook. |
| P7 | **Observability.** Production logs are JSON on stdout (already configured); verify by running the prod stack and parsing log lines as JSON.<br>• Every log line from a full flow passes the masking checks of 11.13. Reuse the Phase 5 security test ideas, and add a test that the production log config has `pretty_backtrace: false` and `enable_logging: false` for the DB.<br>• Monitoring: `deploy/monitoring/queries.sql` holds every 10.10 query with its threshold. Add an `ops_report` Loco task that runs them and prints a JSON summary, exiting non-zero when a threshold is breached. |
| P8 | **Runbooks** in `docs/runbooks/`: `failed-emails.md` (#44/#45, admin retry, bulk retry SQL), `stuck-outbox.md` (lease expired, sweep not running, `failed` outbox recovery, Q13), `db-restore.md` (PITR + `restore.sh` + post-restore sweeps), `release.md` (P5 flow, rollback), `go-live-checklist.md` (secrets, TLS cert, DNS SPF/DKIM/DMARC, SES out of sandbox + region/quota Q16, `List-Unsubscribe` Q15, Multi-AZ Q8, backups, alerts). Write them in English, concise and step by step. |
| P9 | **Load test (3.2).** Use **k6 via its Docker image** (`grafana/k6`, pinned version), with no host install. Scripts live in `deploy/loadtest/`.<br>Scenarios:<br>(a) read APIs (event list and detail) at a stated RPS, checking p95 < 300 ms;<br>(b) contended registration: N users racing for the last seats of one event, checking p95 < 500 ms, zero oversell, and the counter invariant (19.3) afterwards;<br>(c) publish → first fan-out start latency < 5 s.<br>Run against the **local prod stack** (release build), seeded with bulk SQL. Record the hardware, numbers and caveats (single laptop, not production sizing) in `docs/load-test-report.md`. If a target is missed, analyse why and record it. Don't tune blindly. |
| P10 | **Security checks.** `cargo audit` and `cargo deny check` (gnu toolchain caveat: see HANDOFF; run them, or record why not). Header checks through the proxy: HSTS, `X-Content-Type-Options`, frame options, no `Server` version leak. CORS in production allows only `FRONTEND_ORIGIN`. `doctor --environment production` comes out clean inside the stack. The Opus security review (WS-D) produces `docs/security-review.md` with findings by severity. HIGH findings must be fixed. |
| P11 | **Commits.** Local only, `phase6 ws-X: …`. Stage files by name, LF line endings (including shell scripts; add `.gitattributes` `*.sh text eol=lf`), and the `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>` line. Never commit real secrets, `.env.prod`, certificates or dumps. Don't push. |

---

## 1. Workstreams

### WS-A: container, proxy, prod compose, DB roles, release script (P1–P5, P11)
- A1. Dockerfile, `.dockerignore`, nginx config, prod compose, `.env.prod.example`, the production config env flags (P3), and `remote_ip` (P2).
- A2. DB roles and grants (P4), including the V7 verification.
- A3. `deploy/release.sh`, `deploy/smoke.sh`.
- A4. **Verify end to end:** build the image; `docker compose -f deploy/docker-compose.prod.yml up`; migrate as `app_owner`; `doctor --environment production` is clean; the smoke test passes through the proxy over HTTPS; the worker and scheduler run a sweep (check the logs); the rate limit triggers 429 on `/auth/login` past the burst; the client IP reaches the app correctly; the api container cannot DROP tables (role check).
- A5. Notes `## ws-A` with every command and its result. Commit.

### WS-B: ops and observability (P6–P8)
- B1. Backup and restore scripts. Run the **restore drill** on the local prod stack: seed, back up, restore into a separate DB, run smoke + 19.3 + sweeps. Record RTO-like timings.
- B2. JSON log verification and the production log-config test (P7). Add `deploy/monitoring/queries.sql` and the `ops_report` task with tests (thresholds breached and not breached).
- B3. Runbooks (P8).
- B4. Notes and commit.

### WS-C: load test and automated security checks (P9, P10 checks)
- C1. k6 scripts and the seeding SQL. Run scenarios (a)–(c) against the release build in the prod stack. Write `docs/load-test-report.md`.
- C2. `cargo audit` and `cargo deny`; the proxy header checks; the CORS check; `doctor`. Record the outputs.
- C3. Notes and commit.

### WS-D: Opus security review (P10)
- A review against design section 11, the OWASP API Top 10, and the deploy artifacts, producing `docs/security-review.md`. HIGH and MEDIUM findings go back to a Sonnet worker for fixes plus tests.

### Integration (orchestrator)
- Full gate (fmt, clippy, tests).
- Prod stack up from scratch, then the release script, then smoke.
- Restore drill evidence.
- Load-test report.
- No HIGH findings open.
- Design doc: 0.9 (Phase 6 results), 16 status, 18.2 (Q8 decided: platform-neutral VM), 18.3 (V7, V11).
- REPORT.md and HANDOFF.md; commit. Push only if asked.

## 2. Review protocol

The same as earlier phases. A fresh Opus reviewer works read-only on source and writes `review-X.md` and `review-X.json`. BLOCKER and MAJOR findings go back to the worker.
