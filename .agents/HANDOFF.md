# Handoff: Event Management Platform

Last updated: 2026-11-13 (after Phase 2). Read this first, then `AGENTS.md`, `.claude/skills/loco/SKILL.md` and `docs/SYSTEM_DESIGN.md`.

## 1. What the project is

A backend for an event platform. Users register and log in, apply to become speakers, speakers and admins create and publish events, users register for events, and opted-in users get an email when an event is published.

| Item | Value |
|---|---|
| Repo | `C:\cmd-folder\fcaj-sharing\web-source`, branch `main`, no git remote (nothing pushed, CI never ran) |
| Stack | Rust 1.95.0 (`x86_64-pc-windows-msvc`), Loco `loco-rs = "=1.3.1"`, SeaORM 2.0.4 (+ `postgres-array`), PostgreSQL 17, Loco Postgres-backed job queue, Mailpit for local mail, Docker Compose |
| Architecture | Modular monolith; one binary `event_platform-cli` run as API + worker (`start --server-and-worker` in dev) |
| Source of truth | `docs/SYSTEM_DESIGN.md` (Vietnamese, v1.2, about 4,600 lines). Every design decision, schema, API, SQL, test case and the phase roadmap is there. Phase results: 0.4 (Phase 1), 0.5 (Phase 2) |
| Frontend | None yet. **Decided:** Vite SPA served by Loco's static middleware (same origin, no CORS needed in production). Not started |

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

### 2.4 Environment state right now

- **Docker Compose:** running `postgres:17` on host port **55432** and `axllent/mailpit:v1.33.1` on 1025 (SMTP) / 8025 (UI/API).
- **API + worker:** restarted on the Phase 2 build, detached, bound to `0.0.0.0:5150`.
  - Logs: `target\run\server.out.log` / `server.err.log`. PID: `target\run\server.pid`.
  - **Stop it before `cargo build`/`cargo test`**: Windows locks the running exe and linking fails. Restart it afterwards with `Start-Process target\debug\event_platform-cli.exe start --server-and-worker --binding 0.0.0.0` (redirect output to `target\run\`).
- **Firewall:** rule `Event Platform API 5150 (dev)` (TCP 5150 inbound, Private profile). Reachable at `http://100.104.145.74:5150` (Tailscale) and `http://192.168.1.11:5150` (Wi-Fi).
- **Dev DB smoke data:** the dev DB has smoke-test users `smoke-user-155415@example.com` and `smoke-admin-155415@example.com` (admin). They are throwaway; make your own with register → Mailpit link → `task create_admin email:<addr>`.

## 3. Known caveats

- CI file exists but never ran (no remote); skip CI for now (user's call).
- `subscribe_event_announcements` is validated at signup but not stored (Phase 5).
- Password and name length limits are constants in `src/models/users.rs`.
- **Mail:** never use `Mailer::mail*`; the app renders with `tera` 2.x and sends with `deliver_now`.
- Loco logs failed SMTP sends (may echo the recipient) and logs 4xx at `error` level.
- **Tool builds:** `cargo-audit`, `cargo-deny` and `sea-orm-cli` only build with the gnu toolchain. Bind mounts from the repo path don't work in Docker Desktop.
- **Over-limit uploads:** they can show a connection reset instead of 413 on Windows loopback, so tests use `mock_server` for them.
- **`CONSTRAINT_ERRORS`:** matching ignores the SQLSTATE. Add it when the first non-`23505` row is needed.

## 4. What to do next

**Phase 3: Event Management** (design 16), the natural next step:
- migration `events`;
- service `events` (create, update, delete draft, publish **without outbox yet**, cancel), with permission checks inside the transaction (`events FOR UPDATE` → `users FOR SHARE` by id);
- task `complete_past_events`;
- API #24–30, #17, #42, with filtering, sorting and pagination (reuse `listing.rs`, `fetch_page`).

Also:
- the Phase 3 clause of `GET /speakers/{user_id}` (`// Phase 3:` marker in `src/services/speakers.rs`);
- TC-SPK-CON-01 (a)/(c) (publish vs revoke);
- TC-AZ-01..06, 08, TC-PUB-01/03.

After Phase 3, Phases 4 (registration) and 5 (outbox/notifications) can run in parallel. The frontend (Vite SPA served by Loco) can start any time; it would cover auth, profile and speaker flows today.

## 5. How to work in this repo

```powershell
docker compose up -d --wait
cargo loco start --server-and-worker          # http://localhost:5150 (add --binding 0.0.0.0 for LAN/Tailscale)
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace                        # needs the Compose stack; ~140 s integration binary
```

**Workflow used for Phases 1–2:**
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
- Do not modify git config. Commit locally, and do not push without the user's say-so.
- **Shell and files:**
  - Use LF line endings.
  - In PowerShell, write edit scripts to a file with single-quoted strings.
  - Run reads and writes on the same file sequentially.
