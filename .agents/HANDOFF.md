# Handoff: Event Management Platform

Last updated: 2026-11-15 (v1.3 migration M1-M5, frontend SPA, P6-R alignment, live MinIO suite, 5-scenario k6 benchmark, and Phase 6 closeout verified). Read this first, then `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `docs/SYSTEM_DESIGN.md`.

## 1. What the project is

A modular-monolith event management platform serving both the REST API (`/api/v1/*`) and same-origin Vite + React SPA (`frontend/dist`) from one Rust/Loco binary. Users register and log in, apply per-event to become speakers (including private PDF/PPTX slide deck uploads via presigned S3 URLs), register for events, manage notification preferences, and receive event-published notifications via a transactional outbox + lease-fenced workers; admins manage events, review speaker submissions, moderate users, and monitor/retry notifications.

| Item | Value |
|---|---|
| Repo | `C:\cmd-folder\fcaj-sharing\web-source`, branch `main`, remote `origin` = https://github.com/hungxqt/fcajdn-page.git (HTTPS; `main` tracks `origin/main`). Push only when the user asks |
| Backend stack | Rust 1.95.0 (`x86_64-pc-windows-msvc`), Loco `loco-rs = "=1.3.1"` (`storage_aws_s3`), SeaORM 2.0.4 (+ `postgres-array`), PostgreSQL 17, Loco Postgres-backed job queue, OpenDAL (`storage::Aws`), Mailpit + MinIO in dev Compose |
| Frontend stack | Vite 8 + React 19 + TypeScript + React Router 7 + Vitest (`frontend/`), built into `frontend/dist/` and served same-origin by Loco static middleware (`config/production.yaml` sets `static.must_exist: true` and disables CORS; Vite proxies `/api`, `/_ping`, `/_health` in dev) |
| Architecture | Single binary `event_platform-cli` run as API + worker + scheduler (`start --all` in dev; split `api` and single-replica `worker` containers in production Compose) |
| Source of truth | `docs/SYSTEM_DESIGN.md` (Vietnamese, v1.3). Every design decision, forward-only migration spec, schema, 48-endpoint contract, SQL invariant, and test scenario lives there |

## 2. Current state (v1.3)

### 2.1 Migrations & Domain Model (M1-M5)

All 11 migrations in `migration/src/lib.rs` (v1.2 baseline `m20220101`..`m20261230` plus v1.3 forward-only M1-M5 migrations `m20261301_000001_event_participations` through `m20261305_000001_contract_legacy_speaker`) run forward cleanly:

- **Per-event participation (`event_participations`, M1/M2):** Unifies attendee and speaker participation per event with mutually exclusive active participation (`uq_event_participations_active`).
- **Role cleanup & backfill (M2 backfill, `ck_users_role`, M3):** M2 backfilled historical non-draft event speakers into `event_participations` + `speaker_submissions`; M3 removed the global `speaker` role, transitioned users and bumped `token_version`, and tightened `ck_users_role` to `'user' | 'admin'` only.
- **Events & speaker policy (`events`):** Admin-only creation/editing/publishing/cancelling (`policies::can_manage_events`). Events expose `speaker_application_window` (`speaker_applications_enabled`, `speaker_application_closes_at`, computed `is_open`), `speaker_materials_closes_at`, `max_speakers`, and `approved_speaker_count`, plus public `GET /api/v1/events/{id}/program`.
- **Speaker submissions & slide files (`speaker_submissions` M3, `speaker_submission_files` M4):** Proposal submission/edit/withdrawal, co-admin approve/reject with self-review prevention (`reviewer != applicant`) and `max_speakers` enforcement, plus private S3-compatible presigned PUT upload init, magic-byte inspection (`%PDF-` / `PK\x03\x04`) and byte-length verification on completion, author deletion, presigned GET download URLs, and scheduled cleanup task `submission_file_cleanup`.
- **Transactional outbox & email workers:** `publish_in_tx` writes the outbox event and `after_publish_commit` enqueues `OutboxDispatchWorker` (keyset fan-out with lease fencing + checkpoint); `SendEmailNotificationWorker` rate-limits and revalidates before SMTP; periodic sweeps (`outbox_sweep`, `email_notification_sweep`, `complete_past_events`, `submission_file_cleanup`, `purge_history`) are registered in `src/app.rs` and config schedulers.

### 2.2 API Surface (48 Endpoints + Fallback)

Mounted in `src/app.rs`:

- `auth` (`/api/v1/auth/*`), `me` (`/api/v1/me`)
- `events` (`GET /api/v1/events`, `/api/v1/events/{id}`, `/api/v1/events/{id}/program`)
- `registrations` (`event_routes` + `me_routes`)
- `speaker_submissions` (`event_routes`, `me_routes`, `alias_routes` including `/api/v1/my-speaker-submissions` and `/api/v1/my-proposals`, plus slide file init/complete/delete/download endpoints)
- `notification_preferences` (`/api/v1/notification-preferences`, `/api/v1/unsubscribe`)
- `admin_events` (`/api/v1/admin/events/*`), `admin_speaker_submissions` (`/api/v1/admin/speaker-submissions/*`), `admin_users` (`/api/v1/admin/users/*`), `admin_notifications` (`/api/v1/admin/notifications/*`)
- `api_fallback_routes()` (`/api` and `/api/{*rest}` returning JSON `404 not_found` so Loco static SPA fallback never returns HTML for unknown API paths)
- Legacy v1.2 controllers/routes (`me_events`, `speakers`, `speaker_applications`, `admin_speaker_applications`, and `revoke-speaker`) are removed.

### 2.3 Deployment & CI/CD

- **`Dockerfile` & `.dockerignore`:** Multi-stage build (`node:22-bookworm-slim` builds `frontend/dist`, `rust:1.95.0-slim-bookworm` builds `event_platform-cli`, `debian:12-slim` ships both `/usr/app/event_platform-cli`, `config/production.yaml`, and `frontend/dist`). `.dockerignore` excludes `frontend/node_modules/`, `frontend/dist/`, `tests/`, and `tests_e2e/`.
- **Production Compose, Hardening & Ops (`deploy/`):** `deploy/docker-compose.prod.yml` and `deploy/.env.prod.example` wire `STORAGE_BUCKET`, `STORAGE_REGION`, `STORAGE_ENDPOINT` (optional default `""`), `STORAGE_ACCESS_KEY_ID`, `STORAGE_SECRET_ACCESS_KEY`, and `STORAGE_PUBLIC_ORIGIN` (real `deploy/.env.prod.local` stays git-ignored per `.gitignore`). Production boot checks (`src/settings.rs`, `src/transport.rs`) enforce `https://` for `FRONTEND_URL`, `STORAGE_PUBLIC_ORIGIN`, and non-empty `STORAGE_ENDPOINT`, CORS disabled, and `static` enabled with `fallback` disabled. `deploy/postgres/harden.sql` revokes `DELETE` on `users`, `speaker_applications`, `event_participations`, `speaker_submissions`, `speaker_submission_files` and freezes (`REVOKE INSERT, UPDATE, DELETE`) legacy `speaker_applications`/`speaker_profiles`. `deploy/monitoring/queries.sql` runs Queries 1–8 (including Query 6 `approved_speaker_count_drift` and Query 8 `speaker_submission_files` invariants). `deploy/smoke.sh` runs checks 1–10 (plus optional check 11 `SMOKE_RUN_STORAGE_PROBE=1`), and `deploy/loadtest/*` runs 5 v1.3 k6 scenarios (`docs/load-test-report.md`).
- **Dev Compose (`docker-compose.yml` & `.env.example`):** Starts `postgres:17` (host port `55432`), `axllent/mailpit:v1.33.1` (`1025`/`8025`), and `minio/minio` (`9000` S3 API / `9001` console, credentials `minioadmin`/`minioadmin` matching `config/development.yaml` & `config/test.yaml`, with `minio-init` creating `event-platform-dev` and `event-platform-test` buckets).
- **CI (`.github/workflows/ci.yaml`):** Runs `fmt`, `clippy` (`--workspace --all-targets -- -D warnings`), `frontend` (`npm ci`, `npm run lint`, `npm test`, `npm run build`), `test` (runs Postgres 17, Mailpit, and `minio` service container on port `9000` with `STORAGE_*` env vars, builds `frontend/dist`, creates `event_platform_test_queue` and `event-platform-test` bucket, then runs `cargo test --workspace`), and `security` (`cargo audit`, `cargo deny check`).

## 3. Verified test status (2026-11-15)

- `cargo fmt --all -- --check`: PASS (0 diffs)
- `cargo clippy --all-targets -- -D warnings`: PASS (0 warnings across lib, bins, `tests/`, and `tests_e2e/`)
- `cargo test --workspace`: **863 passed; 0 failed; 1 ignored**
  - Unit (`src/lib.rs`): 147 passed, 0 failed, 1 ignored (`argon2id_release_timing`, V11 benchmark)
  - Integration (`tests/mod.rs`): 404 passed, 0 failed, 0 ignored (includes 7 live-MinIO `submission_files` tests in `tests/requests/submission_files.rs`)
  - End-to-End (`tests_e2e/main.rs`): 312 passed, 0 failed, 0 ignored
- Frontend (`frontend/`):
  - `npm run lint`: PASS
  - `npm test`: PASS (`Test Files 4 passed (4)`, `Tests 13 passed (13)`)
  - `npm run build`: PASS (`frontend/dist/` generated; ignored by `frontend/.gitignore`)
- Security, Compose & Schema checks:
  - `cargo audit`: PASS (`526` crates / `1,509` advisories, `0` vulnerabilities, `1` allowed unmaintained warning `RUSTSEC-2024-0449` `unsafe-libyaml 0.2.11` in `deny.toml`)
  - `cargo deny check`: PASS (`advisories ok, bans ok, licenses ok, sources ok`)
  - `docker compose config --quiet` (root & prod `--profile local`): PASS
  - `deploy/monitoring/queries.sql` (`psql -d event_platform_development -v ON_ERROR_STOP=1`): PASS (`11` migrations applied; `registration_counter_drift=0`, `approved_speaker_count_drift=0`, all 5 Query 8 invariants `0`)

## 4. Environment & conventions

- **Local services:**
  ```powershell
  docker compose up -d --wait
  ```
- **Dev backend + frontend:**
  ```powershell
  cargo loco start --all
  cd frontend && npm run dev
  ```
- **Windows build note (`aws-lc-sys`):** Clear `CC` (and `CXX`) before running `cargo` commands on `x86_64-pc-windows-msvc` if an external GCC/MSYS2 compiler is set in `CC`, so `aws-lc-sys` links cleanly with MSVC (`rust-lld` fails on `nanosleep64` otherwise):
  ```powershell
  Remove-Item Env:CC -ErrorAction SilentlyContinue
  Remove-Item Env:CXX -ErrorAction SilentlyContinue
  ```
- **Secrets hygiene:** Keep `deploy/.env.prod.local` untracked/gitignored (matched by `.gitignore` rule `.env.*`); never commit local certs, dumps, or `.env*` secrets.
- **Design & Loco rules:**
  - `docs/SYSTEM_DESIGN.md` wins. Follow `AGENTS.md`: fat models/services, slim controllers, check lock order (`events` -> `event_participations` -> `speaker_submissions` -> `users` -> `speaker_submission_files`, never reversing across transactions).
  - Never log tokens, presigned S3 URLs, AWS secrets, email bodies, or sensitive PII.
  - Validate request DTOs via `ValidJson` / `OptionalValidJson` and keep controller signatures using `OptionalValidJson` for optional JSON bodies (e.g., admin approve).
  - Never roll back migrations automatically in production; always treat `docs/SYSTEM_DESIGN.md` migrations as forward-only.
