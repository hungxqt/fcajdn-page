# Handoff: Event Management Platform

Last updated: 2026-11-14 (Phase 6 paused mid WS-A review fixes: see §2.7 and `.agents/tasks/phase6/PROGRESS.md`). Read this first, then `AGENTS.md`, `.claude/skills/loco/SKILL.md` and `docs/SYSTEM_DESIGN.md`.

## 1. What the project is

A backend for an event platform. Users register and log in, apply to become speakers, speakers and admins create and publish events, users register for events, and opted-in users get an email when an event is published.

| Item | Value |
|---|---|
| Repo | `C:\cmd-folder\fcaj-sharing\web-source`, branch `main`, remote `origin` = https://github.com/hungxqt/fcajdn-page.git (HTTPS; `main` tracks `origin/main`). GitHub Actions CI runs on every push to `main` (first run on `27da3c5` passed). Push only when the user asks |
| Stack | Rust 1.95.0 (`x86_64-pc-windows-msvc`), Loco `loco-rs = "=1.3.1"`, SeaORM 2.0.4 (+ `postgres-array`), PostgreSQL 17, Loco Postgres-backed job queue, Mailpit for local mail, Docker Compose |
| Architecture | Modular monolith; one binary `event_platform-cli` run as API + worker (`start --server-and-worker` in dev) |
| Source of truth | `docs/SYSTEM_DESIGN.md` (Vietnamese, v1.2, about 4,600 lines). Every design decision, schema, API, SQL, test case and the phase roadmap is there. Phase results: 0.4 (Phase 1), 0.5 (Phase 2), 0.6 (Phase 3), 0.7 (Phase 4), 0.8 (Phase 5) |
| Frontend | None yet. **Decided:** Vite SPA served by Loco's static middleware (same origin, no CORS needed in production). **Visual style:** `docs/UI_DESIGN/` (`DESIGN.md`, `theme.css`, `tokens.json`, `variables.css`). It is a monochrome light theme in the shadcn/ui style, with the Geist font and one red accent. Use these tokens; don't invent a palette. Not started |

## 2. What has been done

### 2.1 Design document (`docs/SYSTEM_DESIGN.md`)

Written and reviewed over three rounds (v1.0 → v1.2), checked against Loco source at tag `v1.3.1`. Key mechanisms that must be kept:
- transactional outbox (10.3);
- DB-controlled retry with lease + fencing token (10.4, ADR-013);
- keyset fan-out with `fanout_cursor` / `fanout_upper_bound` (10.5, ADR-015);
- notification email worker rules (10.4.5, ADR-016);
- `AuthEmailWorker` request generations (10.4.6, ADR-014);
- capacity control with `FOR UPDATE` + counter + CHECK (6.11, ADR-011);
- global lock order `speaker_applications` → `events` → `users` (by id) → `event_registrations` (5.6, 7.10.1).

Confirmed product decisions: 18.0. Open: Q8 (hosting/Multi-AZ), Q16 (SES), Q30 (store the revoke-speaker reason?).

### 2.2 Phase 1 (commits `edab647`..`6cb175d`)

Foundation, users/auth, endpoints #1–10. Details: `.agents/tasks/phase1/REPORT.md`.

### 2.3 Phase 2: Speaker Management (commits `01de81d`..`ff8662e` + `phase2 verify`)

Full details: `.agents/tasks/phase2/REPORT.md`, `PLAN.md`, `verification-notes.md`, `review-{a,b,c,d}.md`.

- **Migration** `m20261215_000001_speakers`: `speaker_applications` and `speaker_profiles`, exactly per 19.2.
- **Endpoints** #18–23 and #33–41: speaker applications, own/public speaker profile, admin review (approve/reject), admin users (list/detail/suspend/reactivate/revoke-speaker).
- **Code:**
  - `src/services/{speakers,admin_users}.rs`
  - `src/authz/policies.rs`
  - `src/extractors/listing.rs` (`PageParams` with `lenient_u64`, `ilike_pattern`, `invalid_sort`) and `OptionalValidJson` in `valid_json.rs`
  - `src/views/{common,speakers,admin}.rs` (`ListResponse {data, meta}`)
  - `src/controllers/{speaker_applications,speakers,admin_speaker_applications,admin_users}.rs`
  - five new 409 `AppError` variants and a `CONSTRAINT_ERRORS` row
  - `services::fetch_page`, which keeps the DbErr → 503 mapping (don't use `loco_rs::model::query::paginate`)
- **Tests:** 49 unit + 173 integration, all passing, with no flakes over 9 full runs. They include TC-SPK-01/02, TC-AZ-09, TC-SPK-CON-01(b), the lock-timeout 503 case, BOLA, mass assignment and secret scans. A live smoke test (server + Mailpit) passed.
- **Conventions established** (follow them in Phase 3+):
  - **Validation errors:** a missing or null required field gives `400 invalid_request`; a rule violation gives `400 validation_failed`. Nested and list validation errors are reported under the leaf or parent field name.
  - **Imports:** don't `use loco_rs::prelude::*` in a controller whose DTO uses `#[validate(nested)]` (ambiguous `.validate()`).
  - **Generator:** `cargo loco generate controller <name> --auth`. This Loco version has no `--api` flag. Remove the generated stub tests.
  - **ILIKE:** sea-query's `ilike().escape()` emits invalid SQL. Use constant SQL with `Expr::cust_with_values("… ILIKE $1 ESCAPE chr(92)", [pattern])`.
  - **Truncate:** `App::truncate` deletes in FK order (`truncate_table` = `DELETE`). Add new tables to it, children first.
  - **Lock order:** submit and profile update take `users FOR SHARE` before writing the speaker tables (documented in 5.6).

### 2.4 Phase 3: Event Management (commits `cc10832`..`c9481bf` + `phase3 verify`)

Full details: `.agents/tasks/phase3/REPORT.md`, `PLAN.md` (decisions E1–E15), `verification-notes.md`, `review-{a,b,c,d}.md`.

- **Migration** `m20261220_000001_events` (exactly per 19.2). Task `complete_past_events`, plus a `scheduler:` block in dev/prod config. The scheduler runs only with `cargo loco scheduler` or `start --all`, not with `--server-and-worker`.
- **Endpoints** #24–30, #17, #42. The public speaker profile now includes past speakers of non-draft events. `GET /admin/users/{id}` has `managed_event_count`.
- **Code:**
  - `src/services/events.rs`: write side `create`/`update`/`delete`/`publish` (= `publish_in_tx` + no-op `after_publish_commit`, the **Phase 5 hook** for the outbox)/`cancel`, locking in `lock_and_guard`; read side `get_for_viewer`/`list_*`, `EventFilter`.
  - `src/views/events.rs` (`EventView`, `EventSummaryView`).
  - `src/controllers/{events,me_events,admin_events}.rs`.
  - Event policies in `authz/policies.rs`.
  - `double_option` / `trimmed_double_option` in `valid_json.rs` (PATCH absent vs null).
  - `views::common::rfc3339`.
  - Test helpers `insert_event`, `row`, `valid_event_body`, `make_speaker` in `tests/support`.
- **Tests:** 58 unit + 266 integration pass. They cover TC-AZ-01..06 and 08, TC-PUB-01/03, TC-SPK-CON-01 (a)(c), and TC-PUB-CON-01 (event part).
  - Deterministic lock proofs (`blocked_then` + `pg_blocking_pids`).
  - Randomised races that really overlap, with both orders observed.
  - BOLA, mass-assignment and no-echo security tests.
- **New conventions:**
  - **Ex-speaker writes:** a write on a draft whose `speaker_id` is an ex-speaker returns 403, and GET returns 404 (design 7.10).
  - **Validation errors:**
    - A value that can't be parsed into the field's type returns `invalid_request`.
    - Nested errors are reported under the leaf name (`errors.type`).
    - Location fields that don't apply to the type are ignored and stored as NULL.
  - **Race tests:**
    - Release both sides from one Barrier with a sub-ms alternating busy-wait offset.
    - Measure overlap and assert serialisable end states.
    - Never assert that both branches occur (flaky).
    - Prove each lock with a deterministic blocked test.

### 2.5 Phase 4: Event Registration (commits `7ab4203`..`6df00ce` + `phase4 verify`)

Full details: `.agents/tasks/phase4/REPORT.md`, `PLAN.md` (decisions R1–R11), `verification-notes.md`, `review-{a,b,c,d}.md`.

- **Migration** `m20261225_000001_event_registrations`. Task `check_registration_counters` runs the 19.3 reconciliation and exits non-zero if any counter is off.
- **Endpoints** #14, #15, #16, #31, #32. The Phase 3 placeholders are filled:
  - `viewer.registration_*` on `GET /events/{id}`;
  - `online_url` shown to registered viewers;
  - `registration_count` on admin user detail.
- **Code:**
  - `src/services/registrations.rs`: `register` and `cancel` (locks event, then registration), `list_mine`, `get_mine`, `list_attendees` (decides the admin-only email in the service).
  - `src/models/event_registrations.rs`: `upsert_registered` via `OnConflict::action_and_where` (V4), `effective_status`.
  - `src/views/registrations.rs`, `src/controllers/registrations.rs` (`event_routes`, `me_routes`).
  - `CONSTRAINT_ERRORS` rows are now `(sqlstate, constraint, builder)`.
- **Tests:** 66 unit + 332 integration. TC-CON-01..05 and TC-AZ-07 pass, and the concurrency file passed 20 runs in a row.
- **New conventions:**
  - Change counters only with SQL expressions. A decrement is guarded with `WHERE count > 0`, and 0 rows updated means `Internal` (drift becomes visible).
  - For bulk users in tests, insert by SQL with one precomputed password hash. Bound in-flight concurrent calls below the pool size (25).

### 2.6 Phase 5: Notifications (done 2026-11-14, commits `b0ef859`..`0557272` + `phase5 verify`)

Full details:
- `.agents/tasks/phase5/REPORT.md`
- `PROGRESS.md` (files, decisions)
- `PLAN.md` (N1–N14)
- `verification-notes.md`
- `review-{a..e}.md`

**All 45 endpoints of design 8.2 now exist.**

What was built:
- **Outbox:** `publish_in_tx` writes the outbox row, and `after_publish_commit` enqueues it.
- **Fan-out:** `OutboxDispatchWorker` fans out in keyset batches with a lease, fencing and a checkpoint.
- **Sending:** `SendEmailNotificationWorker` takes a rate-limiter permit before claiming and revalidates before SMTP. Retries are kept in the DB, and Loco's `max_retries` is 0.
- **Tasks:** `outbox_sweep`, `email_notification_sweep` and `purge_history`.
- **Endpoints:** preferences #11–13 (signup opt-in stored), admin #43–45.

Code:
- `src/services/{outbox,email_notifications,notification_preferences,admin_notifications,rate_limiter,unsubscribe_tokens}.rs`
- `src/workers/{outbox_dispatch,send_email_notification}.rs`
- `src/mailers/event_notifications.rs`

Tests and checks:
- 113 unit + 450 integration pass.
- A real Mailpit run and a scheduled sweep run were observed.

New conventions:
- **Scheduler:** it runs only with `cargo loco start --all` or `cargo loco scheduler`. Dev now uses `--all`.
- **Notification SQL:** it follows design 10.4/10.5 word for word. Any change must be checked against the text and the lease/fencing tests.
- **Fault-injection tests:** they alter the schema inside `#[serial]` tests with a restore guard. The test DB is recreated at boot (`dangerously_recreate`).

### 2.7 Phase 6: Production Readiness (PAUSED 2026-11-14, user asked to stop)

**Read `.agents/tasks/phase6/PROGRESS.md` first.** It covers the status, what is built, the open review findings, which ones the WIP branch already contains, and the exact next steps.

- **User decisions:**
  - Target: a platform-neutral VM, with one Docker image and a production docker-compose (nginx, api, worker+scheduler, migrate, Postgres).
  - Scope: all three areas (container/deploy, ops/observability, security/load test), repo-side and verified locally.
  - Design question Q8 is therefore decided.
- **Done:** plan `39bcc25`; WS-A `f27fefc` (Dockerfile, `deploy/`, DB roles with a separate `loco_queue` schema for the queue role, release and smoke scripts), on `main`, not pushed.
- **In progress:** the WS-A review fixes (2 MAJOR, 11 MINOR in `.agents/tasks/phase6/review-a.md`). Partial and **untested** work is on branch **`wip/phase6-ws-a-review-fixes`** (`bd4ac63`).
- **Not started:** WS-B (backup/restore drill, logs, monitoring, runbooks), WS-C (k6 load test, audit/deny), WS-D (Opus security review), and integration.

### 2.8 Environment state right now

- **Docker Compose:** running `postgres:17` on host port **55432** and `axllent/mailpit:v1.33.1` on 1025 (SMTP) / 8025 (UI/API).
- **Dev server: STOPPED** (stopped for the Phase 6 builds). Start it with `Start-Process target\debug\event_platform-cli.exe start --all --binding 0.0.0.0` (port 5150, logs in `target\run\`, PID in `target\run\server.pid`). Stop it before `cargo build`/`cargo test`.
- **Prod-like Compose stack (`deploy/docker-compose.prod.yml`): down.** Its local env file is `deploy/.env.prod.local` (git-ignored, random local secrets). Ports: 8443 HTTPS, 8080 HTTP, 127.0.0.1:18025 Mailpit. Bring-up commands are in `.agents/tasks/phase6/PROGRESS.md`.
  - Logs: `target\run\server.out.log` / `server.err.log`. PID: `target\run\server.pid`.
  - **Stop it before `cargo build`/`cargo test`**: Windows locks the running exe and linking fails. Restart it afterwards with `Start-Process target\debug\event_platform-cli.exe start --server-and-worker --binding 0.0.0.0` (redirect output to `target\run\`).
- **Firewall:** rule `Event Platform API 5150 (dev)` (TCP 5150 inbound, Private profile). Reachable at `http://100.104.145.74:5150` (Tailscale) and `http://192.168.1.11:5150` (Wi-Fi).
- **Dev DB smoke data:** the dev DB has throwaway smoke-test users (`smoke-*`, `smoke3-*`, `smoke4-*@example.com`; the `*-admin-*` ones are admins), plus a few `Smoke…` events and registrations. Make your own with register → Mailpit link → `task create_admin email:<addr>`.

## 3. Known caveats

- CI (`.github/workflows/ci.yaml`) runs on push to `main` and passes. Annotations to address eventually: `actions/checkout@v4` runs on deprecated Node 20, and `ubuntu-latest` moves to Ubuntu 26.
- `subscribe_event_announcements` is validated at signup but not stored (Phase 5).
- Password and name length limits are constants in `src/models/users.rs`.
- **Mail:** never use `Mailer::mail*`; the app renders with `tera` 2.x and sends with `deliver_now`.
- Loco logs failed SMTP sends (may echo the recipient) and logs 4xx at `error` level.
- **Tool builds:** `cargo-audit`, `cargo-deny` and `sea-orm-cli` only build with the gnu toolchain. Bind mounts from the repo path don't work in Docker Desktop.
- **Over-limit uploads:** they can show a connection reset instead of 413 on Windows loopback, so tests use `mock_server` for them.
- **`CONSTRAINT_ERRORS`:** matching ignores the SQLSTATE. Add it when the first non-`23505` row is needed.

## 4. What to do next

All backend feature phases (1–5) are done. Phase 6 is **in progress and paused**. The exact continuation steps are in `.agents/tasks/phase6/PROGRESS.md` §4:
1. Finish and verify the WS-A review fixes from the WIP branch.
2. WS-B.
3. WS-C.
4. WS-D security review.
5. Integration.

The frontend comes after, or in between, as the user decides.

Background for **Phase 6: Production Readiness** (design 16 Phase 6, 3.x, 11, 13–14). Q8 is decided: a platform-neutral VM. Q16 (SES region/quota) is still open and is an operator item.
- Load test of contended registration and the read APIs (6.11, Q1).
- JSON logs, sensitive-data masking, and the monitoring queries and alerts of 10.10.
- Security review against section 11 (BOLA, CORS, rate-limit edge, headers, `cargo audit`/`deny`).
- DB roles (11.15, V7).
- Dockerfile, release process (14.6), backup/PITR and a restore drill.
- SES out of the sandbox, with SPF/DKIM/DMARC; `List-Unsubscribe` (Q15).
- Runbooks: failed emails, a stuck outbox, DB restore.
- The leftover test-strength MINORs in `.agents/tasks/phase5/REPORT.md` §5.

**Frontend:** a Vite SPA served by Loco, styled with `docs/UI_DESIGN/`. Every API it needs now exists (all 45 endpoints).

## 5. How to work in this repo

```powershell
docker compose up -d --wait
cargo loco start --all                        # server + worker + scheduler, http://localhost:5150 (add --binding 0.0.0.0 for LAN/Tailscale)
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace                        # needs the Compose stack; ~390 s integration binary
```

**Workflow used for Phases 1–5.** Opus reviewers can hit the 5-hour usage limit. If a review stops, resume it with SendMessage after the reset.
- Opus writes `.agents/tasks/phaseN/PLAN.md` (contract, decisions, file ownership).
- Sonnet workers implement sequential workstreams and commit `phaseN ws-X: …`.
- A fresh Opus reviewer writes `review-X.md/json` after each workstream; findings are fixed in follow-up commits.
- Haiku does cheap conformance checks.
- Opus integrates (design doc section 0.x, REPORT.md, this file).
- Keep the workstreams sequential: they share one test DB and the exe gets locked.

**Rules:**
- `docs/SYSTEM_DESIGN.md` wins. Record discrepancies with Loco 1.3.1 in section 0 and 18.3 instead of silently diverging.
- Follow `AGENTS.md`: generate with `cargo loco generate`, use Loco batteries, slim controllers, logic in services/models.
- Never put tokens, email bodies, addresses or free-text input in job payloads or logs.
- Do not modify git config. Commit locally, and push to `origin` only when the user asks.
- **Shell and files:**
  - Use LF line endings.
  - In PowerShell, write edit scripts to a file with single-quoted strings.
  - Run reads and writes on the same file sequentially.
