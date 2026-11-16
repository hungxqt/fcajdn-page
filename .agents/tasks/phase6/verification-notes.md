# Phase 6 verification notes

Each workstream appends its own `## ws-X` section: what was built, commands run with their real results, deviations from PLAN.md, open issues.

## ws-A

Container image, nginx proxy, production compose, DB roles, release and smoke scripts (PLAN P1-P5, P11). Environment: Windows 11, Docker Desktop 29.7.2 / Compose v5, branch `main`, base `39bcc25`.

### Files

Created:
- `Dockerfile`, `.dockerignore`, `.gitattributes` (`*.sh`, `*.conf`, `*.sql`, `Dockerfile` use LF)
- `deploy/docker-compose.prod.yml`, `deploy/.env.prod.example`
- `deploy/nginx/{Dockerfile,nginx.conf.template,40-selfsigned-cert.sh}`
- `deploy/postgres/{Dockerfile,roles.sql,harden.sql,10-roles.sh,entrypoint-tls.sh}`
- `deploy/release.sh`, `deploy/smoke.sh`
- `src/client_ip.rs`, `tests/requests/client_ip.rs`

Changed: `config/production.yaml` (header docs, `remote_ip`, `MAILER_TLS`), `config/test.yaml` (`remote_ip` on), `src/app.rs` (`Hooks::middlewares`), `src/lib.rs`, `tests/requests/mod.rs`, `.gitignore` (`!.env.prod.example`), `.env.example` (`MAILER_TLS`), `README.md` (short section).

Not committed, git-ignored: `deploy/.env.prod.local` (random local secrets, kept on disk for WS-B/C).

### Design as built

- **Image.** `rust:1.95.0-slim-bookworm` builder (`RUSTUP_TOOLCHAIN=1.95.0` so rustup does not fetch clippy/rustfmt for `rust-toolchain.toml`), `cargo build --release --locked --bin event_platform-cli` with BuildKit cache mounts (registry, git, target). Runtime `debian:12-slim@sha256:734a72b3...` (pinned by digest) + `ca-certificates`, user uid 10001, `config/` and the binary only, no HEALTHCHECK. Mail templates are embedded: both mailers (`src/mailers/auth.rs`, `src/mailers/event_notifications.rs`) use `include_dir!`, so `src/` is not copied. `ENV LOCO_ENV=production`, `CMD ["start"]`.
- **Compose** (`name: event-platform-prod`): `postgres` (own image, own volume `pgdata`), `mailpit` v1.33.1, `migrate` (`db migrate` as `app_owner`), `db-grants` (psql `harden.sql` as `app_owner`), `api` (`start`), `worker` (`start --worker --scheduler`, `replicas: 1`), `proxy`, plus `doctor` (profile `tools`, not started by `up`). api and worker run `read_only`, `cap_drop: ALL`, `no-new-privileges`, tmpfs `/tmp`. Only the proxy and Mailpit's UI publish ports.
- **Ports used.** Host 8443 (HTTPS), 8080 (HTTP, redirect), 127.0.0.1:18025 (Mailpit UI/API). Postgres, api, SMTP are not published. No clash with the dev stack (55432, 1025, 8025, 5150). `PROXY_BIND_ADDR` defaults to 127.0.0.1.
- **nginx.** `limit_req` zones `auth` (10 r/m, burst 5, `nodelay`) on `/api/v1/auth/` and `api` (300 r/m, burst 50) on `/`; `limit_req_status 429` with a JSON body and `Retry-After`. `/_ping|_health|_readiness` allowed from 127/8, 10/8, 172.16/12, 192.168/16 only (a public client gets 403). HTTP -> 301 to HTTPS on `PROXY_HTTPS_PORT`. HSTS `max-age=15552000; includeSubDomains` (the app's own HSTS header is hidden, so exactly one is sent). TLS 1.2/1.3. `X-Forwarded-For` is overwritten with `$remote_addr` (never appended). The access log uses a custom format without query string, User-Agent or XFF (11.13); the stock `main` log (which has them) is removed in the Dockerfile. Self-signed cert generated at container start (`40-selfsigned-cert.sh`) unless a real `tls.crt`/`tls.key` is mounted at `/etc/nginx/certs`.
- **Postgres image.** Roles at first init (`roles.sql` via `10-roles.sh`), TLS with a self-signed cert generated at start (`entrypoint-tls.sh`), so `sslmode=require` (the secure default) is exercised locally. Superuser is `db_admin` (a `pg_` prefix is refused by initdb).

### Env flags added

All documented in `deploy/.env.prod.example` and the `config/production.yaml` header.

| Flag | Default | Purpose |
|---|---|---|
| `MAILER_TLS` (`production.yaml`) | `starttls` | `starttls` / `implicit` / `none`. `none` only for the local Mailpit sink |
| `DB_SSLMODE` (compose only) | `require` | goes into `DATABASE_URL` / `QUEUE_URL` as `?sslmode=`. The yaml itself has no TLS switch |
| `DB_HOST`, `DB_PORT`, `POSTGRES_DB`, `POSTGRES_SUPERUSER` | `postgres`, 5432, `event_platform`, `db_admin` | managed Postgres or renamed DB |
| `APP_OWNER_PASSWORD`, `APP_RUNTIME_PASSWORD`, `APP_QUEUE_PASSWORD`, `POSTGRES_PASSWORD` | required | role passwords (letters/digits only: they go into URLs) |
| `IMAGE_TAG` | `local` | `release.sh` sets the git SHA |
| `PROXY_BIND_ADDR`, `PROXY_HTTPS_PORT`, `PROXY_HTTP_PORT`, `MAILPIT_UI_PORT` | 127.0.0.1, 8443, 8080, 18025 | host binding |
| `PROXY_AUTH_RATE/BURST`, `PROXY_API_RATE/BURST` | `10r/m`/5, `300r/m`/50 | per-IP limits (WS-C can raise them for load tests) |

`DATABASE_URL` and `QUEUE_URL` are separate keys (`database.uri`, `queue.uri`); they can differ, and here they do (app_runtime vs app_queue).

### remote_ip

`production.yaml`: `remote_ip: {enable: true, source: RightmostXForwardedFor}`. Nothing in the app consumed the resolved address (rate limiting is at the edge), so there was nothing to observe. Added `src/client_ip.rs`: a `MiddlewareLayer` placed directly **inside** `remote_ip` (via `Hooks::middlewares`; layers added in `after_routes` run outside Loco's stack and would never see the extension) that emits one `debug`-level event `client ip resolved` with `client_ip` and `client_ip_source`. Silent at the production `info` level.
- Test: `tests/requests/client_ip.rs` (`remote_ip` enabled in `config/test.yaml` with the same source): header `X-Forwarded-For: 198.51.100.77, 203.0.113.7` resolves to `203.0.113.7`, and the spoofed prefix is not used. Passes.
- Live proof (`LOG_LEVEL=debug` on the api only, then restored to `info`):
  - curl from the host with a forged `X-Forwarded-For: 9.9.9.9` and a forged `X-Real-IP: 8.8.8.8`: api logged `client_ip":"172.20.0.1","client_ip_source":"forwarded"` (the Docker gateway that nginx saw as `$remote_addr`); neither forged value, and not the proxy's own address `172.20.0.6`.
  - `wget` from inside the proxy container with a forged `X-Forwarded-For: 7.7.7.7`: api logged `client_ip":"127.0.0.1"`, source `forwarded`.
  - the container healthcheck (direct to the api, no proxy header) logged `client_ip_source":"socket"`, as designed.
  - On Docker Desktop the host client appears as the gateway address, not a LAN address; that is Docker Desktop NAT, not the proxy.

### A4 end-to-end results (real output)

Env file `deploy/.env.prod.local` (random local secrets, git-ignored): `DB_SSLMODE=require`, `MAILER_TLS=none`, `MAILER_HOST=mailpit`, `MAILER_PORT=1025`.

1. **Image build.** `docker build -t event-platform:phase6-a --build-arg BUILD_SHA=39bcc25 .` succeeded. Cold build (empty cache mounts): 6 min 39 s wall (13:15:33 to 13:22:12), of which `cargo build --release --locked` was 346.9 s. A rebuild with unchanged sources is a cached no-op (seconds). Image size: **169 MB** on disk (`docker images`), **42.4 MB** content (`docker image inspect` Size = 42,371,319). Runs as uid 10001. Proxy image 103 MB, Postgres image 665 MB.
2. **Stack up.** `docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod.local up -d` from a clean volume (after `down -v`). `migrate` (as `app_owner`) applied all 6 migrations and exited 0; `db-grants` exited 0 (`REVOKE`, `REVOKE`); api healthy; worker up; proxy healthy. Tables are owned by `app_owner`; `pg_loco_queue` is in schema `loco_queue`, owned by `app_queue`.
3. **doctor.** `docker compose ... --profile tools run --rm --no-deps doctor` (service `doctor`, command `doctor --environment production`):
   ```
   production settings: safe
   DB connection: success
   postgres queue: queue connection: success      (exit 0)
   ```
   **Could not pass as app_runtime, by design.** Run with the api's own role, doctor says `DB connection: fails - current user has no access to tables in the database`. Loco's `verify_access` runs `SELECT * FROM pg_catalog.pg_tables WHERE tableowner = current_user`, so a DML-only role that owns nothing can never pass. The `doctor` service therefore runs with `app_owner` as `DATABASE_URL` (the queue check still runs as `app_queue`). Runtime connectivity as `app_runtime` is proven by the api's `/_readiness` (healthy) and by the smoke test. WS-D should know doctor does not exercise the runtime credentials.
4. **Smoke.** `deploy/smoke.sh https://localhost:8443`:
   ```
   GET /_readiness                   ok   200
   POST /auth/register               ok   202
   verification mail in Mailpit      ok   arrived (token redacted)
   POST /auth/verify-email           ok   200
   POST /auth/login                  ok   200 (token redacted)
   GET /api/v1/events                ok   200
   SMOKE PASSED
   ```
   The mail went through the stack's own Mailpit (127.0.0.1:18025). Smoke also ran as step 6 of `deploy/release.sh` (below).
5. **Worker sweeps as JSON.** The worker logged the scheduled `outbox_sweep` and `email_notification_sweep` every minute, for example `{"timestamp":"2026-11-14T06:25:00.192481Z","level":"INFO","fields":{"message":"outbox_sweep finished","task":"outbox_sweep","marked":0,"enqueue_failures":0},"target":"event_platform::services::outbox"}`, and `auth email job finished ... "outcome":"sent"`. All 15 `{`-lines parsed as JSON. **Note for WS-B (P7):** the scheduler runs each task as a subprocess, and its stdout also carries the tasks' plain `println!` lines (`Outbox sweep: 0 marked, 0 enqueue failure(s)`, `Email notification sweep: ...`) in the worker container log. Those lines are not JSON.
6. **Edge.**
   - 12 rapid `POST /api/v1/auth/login`: `401 401 401 401 401 401 429 429 429 429 429 429` (burst 5 plus 1 pass, then 429 from nginx). The 429 body is `{"error":"rate_limited","description":"Too many requests. Try again later."}` with `Retry-After: 6` and HSTS.
   - `curl -i http://localhost:8080/api/v1/events?x=1` gives `301`, `Location: https://localhost:8443/api/v1/events?x=1`.
   - HTTPS responses carry `Strict-Transport-Security: max-age=15552000; includeSubDomains` exactly once, plus the app's `x-content-type-options: nosniff`, `x-frame-options: sameorigin` and CSP. `Server: nginx` (no version). No `X-Powered-By`.
   - `/_readiness` through the proxy from the host returns 200: Docker Desktop makes the host look like the private gateway `172.20.0.1`, which the health `allow` list permits. The 403 for a public source address was **not** exercised locally.
   - Access log check: a request with `?token=SECRET` and a forged `X-Forwarded-For` was logged as `172.20.0.1 [..] "GET /api/v1/events HTTP/1.1" 200 76 rt=0.099 rid=...`: no query string, no User-Agent, no XFF.
7. **Roles (psql over TLS with `PGSSLMODE=require`; `pg_stat_ssl` showed `ssl = t` for app_runtime).** As `app_runtime`:
   - `DROP TABLE users`: `ERROR: must be owner of table users`
   - `CREATE TABLE x()`: `ERROR: permission denied for schema public`
   - `ALTER TABLE users ADD COLUMN zz int`: `must be owner of table users`
   - `TRUNCATE users`: `permission denied for table users`
   - `DELETE FROM users`: `permission denied for table users` (revoked by `harden.sql`); `DELETE FROM events WHERE false`: `DELETE 0` (allowed, the app deletes drafts)
   - `INSERT INTO seaql_migrations ...`: `permission denied for table seaql_migrations`
   - `SELECT FROM loco_queue.pg_loco_queue`: `permission denied for schema loco_queue`
   - `SELECT`, `INSERT` and `UPDATE` on app tables work.
   As `app_queue`: `CREATE TABLE public.x()` gives `permission denied for schema public`; app tables are invisible; `SELECT count(*) FROM pg_loco_queue` works. `rolsuper = f` for all three roles.
   - **Future migrations:** as `app_owner` I created `zz_probe`. `app_runtime` could `INSERT` and `SELECT` it at once (default privileges), and its `DROP TABLE zz_probe` was refused. No post-migrate grant step is needed; `db-grants` only removes privileges.
8. **Cleanup.** See the end of this section.

`deploy/release.sh` (full run, `bash deploy/release.sh`, 1 min 22 s with a warm cache): `release: 39bcc25 previous api image: event-platform:phase6-a`, steps 1/6 to 6/6 (build, migrate + db-grants, doctor with three green checks, worker restart, api + proxy restart and wait, smoke), `SMOKE PASSED`, exit 0. Migrations were already applied, so that pass was a no-op for the schema.

### V7 result (design 11.15, 18.3)

Question: can Loco boot the queue with `app_queue` once it lacks `CREATE` on the schema?
- **Same schema as the app (`public`): NO.** Tested in a scratch database with the real app (`start --worker` with `QUEUE_URL` as `app_queue`):
  - A: no table and no `CREATE` on `public`: boot fails, `permission denied for schema public` (42501).
  - B: `GRANT CREATE ON SCHEMA public TO app_queue`: the first boot creates `public.pg_loco_queue` (owner `app_queue`) and prints `worker is online`.
  - C: `REVOKE CREATE`, table exists: boot **fails again** with `permission denied for schema public`. Statement-level reproduction with psql as `app_queue` without `CREATE`: `ALTER TABLE ... ADD COLUMN IF NOT EXISTS` works (as table owner, also when the column is missing), but **`CREATE [UNIQUE] INDEX IF NOT EXISTS` fails even when the index exists**, because Postgres checks `CREATE` on the schema before it checks the name. Loco runs three of those on every boot (`initialize_database`).
- **Own schema: YES, and this is what was built.** `roles.sql` creates schema `loco_queue AUTHORIZATION app_queue` and runs `ALTER ROLE app_queue IN DATABASE ... SET search_path = loco_queue`. Loco's unqualified SQL then lands there. `app_queue` holds `CREATE` only inside its private schema and nothing in `public`; it cannot read or create app tables. Verified: api and worker boot with `QUEUE_URL` = `app_queue`, `pg_loco_queue` has owner `app_queue` and schema `loco_queue`. No fallback to `app_owner` was needed.
- **Caveat to record:** the 11.15 wording "app_queue without CREATE on the schema" cannot hold for any schema Loco 1.3.1 writes to. The mitigation is isolation of that schema. `DATABASE_URL` and `QUEUE_URL` may differ in this Loco version (separate `database.uri` and `queue.uri` keys); verified.
- On managed Postgres (RDS) the operator runs `roles.sql` once; the `search_path` setting is per role and database.

### Cleanup (A4 item 8)

`docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod.local --profile tools down -v` removed all containers, the network and the volume `event-platform-prod_pgdata`. `docker ps` afterwards shows only the dev stack (`web-source-postgres-1`, `web-source-mailpit-1`) and unrelated searxng containers. The built images (`event-platform`, `-proxy`, `-postgres`, tags `phase6-a` and `39bcc25`) and `deploy/.env.prod.local` stay on disk for WS-B/C. The dev server was stopped for the build and tests and is left stopped (orchestrator restarts it).

### Gate

Dev server stopped first.
- `cargo fmt --all -- --check`: clean.
- `cargo clippy --workspace --all-targets -- -D warnings`: clean.
- `cargo test --workspace`: **113 unit passed, 451 integration passed** (baseline 113 + 450, plus the new `requests::client_ip::rightmost_forwarded_for_is_the_resolved_client_ip`), 0 failed. Integration binary: 368 s.

### Bring the stack up (for WS-B / WS-C)

```sh
cd C:/cmd-folder/fcaj-sharing/web-source
# images already built: event-platform:phase6-a (IMAGE_TAG=phase6-a in deploy/.env.prod.local)
docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod.local up -d      # ~1 min, adds --build to rebuild
deploy/smoke.sh https://localhost:8443
docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod.local --profile tools run --rm --no-deps doctor
docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod.local down -v
```

Handy: `... exec -T postgres psql -U db_admin -d event_platform` (superuser, local only); app roles with `-h postgres -U app_runtime` and `PGPASSWORD` from the env file. For WS-C load tests through the proxy raise `PROXY_AUTH_RATE/BURST` and `PROXY_API_RATE/BURST` in the env file; the defaults 429 quickly by design.

### Deviations and open points

1. **Queue schema.** `app_queue` works in its own schema `loco_queue`, not in `public`, because `CREATE INDEX IF NOT EXISTS` needs `CREATE` on the schema at every boot (V7 above). Design 11.15 asked for "owner of pg_loco_queue" and a revoked `CREATE`; the former holds, the latter is impossible in Loco 1.3.1. Needs a line in 18.3 V7 at integration.
2. **`doctor` runs as `app_owner`** (service `doctor`, profile `tools`), because Loco's DB check needs the role to own a table. The release script runs it that way.
3. **Application code changed beyond config:** `src/client_ip.rs` and `Hooks::middlewares` in `src/app.rs` (a debug-level log of the resolved client IP), with a test, to make `remote_ip` observable. Nothing consumed the address before. No behaviour change at `info` level, no new dependency.
4. **`remote_ip` source** is `RightmostXForwardedFor`: nginx overwrites `X-Forwarded-For` with `$remote_addr`. Loco 1.3.1 has no trusted-proxy CIDR list, so the API must only be reachable through the proxy (compose publishes no api port).
5. **Health endpoints through the proxy** are allowed from private ranges instead of being unexposed, so the local smoke test (which reaches the proxy from Docker's private gateway) can use `/_readiness`. The 403 path for public sources was not exercised.
6. **Mailer TLS.** `none` is used locally (Mailpit has no cert); the production default stays `starttls`. The Postgres TLS path (`sslmode=require`, self-signed cert) is exercised locally.
7. **Optional hardening done:** `DELETE` revoked from `app_runtime` on `users`, `speaker_applications`, `event_registrations` (verified the app never deletes those), and write privileges on `seaql_migrations`. `speaker_profiles` and `notification_preferences` keep `DELETE` (not listed in 11.15).
8. **Not done / out of scope for WS-A:** the real 403 for non-private `/_readiness` callers, a rolling (zero-downtime) api restart (a single api container restarts in place; a second replica needs a load-balancer-level rolling deploy), image vulnerability scan (Trivy is in 11.16 as a CI step), and `cargo audit`/`deny` (WS-C). `stop_grace_period` of the worker is 30 s; whether an in-flight job survives a restart was not tested.
9. **Tooling notes.** `openssl rand -base64` on this Git for Windows wraps lines with CRLF, which broke a YAML-rendered `JWT_SECRET` at boot (`could not find expected ':'`). Generate secrets with `python3 -c "import os,base64;print(base64.b64encode(os.urandom(64)).decode())"` or `openssl rand -hex`, and strip `\r`. Postgres refuses superuser names starting with `pg_`. The Bash tool failed on large heredocs here; the compose file and env example were written with the file tool.

### ws-A review fixes

Commit `b72b283` (`phase6 ws-A: review fixes (nginx dynamic resolve, local-only Mailpit, transport guard)`). Closed MAJOR-1, MAJOR-2, and m1–m10 (m11 deferred to WS-B):

- **Gate:** `cargo fmt --all -- --check` clean; `cargo clippy --workspace --all-targets -- -D warnings` clean; `cargo test --workspace` passed **118 unit + 451 integration**, 0 failed (integration 361.74 s), including 5 unit tests in `src/transport.rs` (`sslmode_values`, `mailer_tls_none_detection`, `findings_lists_every_issue`, `enforce_behavior`, `check_config_accepts_secure_production_and_rejects_each_insecure_field`).
- **MAJOR-1 (dynamic DNS resolution for `api`):**
  - Force-recreating `api` (`up -d --no-deps --force-recreate --wait api`) without restarting `proxy` returned HTTP `200` on `/api/v1/events`.
  - IP-squat reproduction: removed `api` (previously `172.20.0.4`), held `172.20.0.4` with a temporary `alpine:3.22` container, recreated `api` (assigned `172.20.0.7`), waited 12 s for `resolver 127.0.0.11 valid=10s`, and queried `https://localhost:8443/api/v1/events` three times without restarting `proxy`: `200 200 200`.
- **MAJOR-2 (local-only Mailpit & explicit `MAILER_HOST`):**
  - Default service list (`docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod.local config --services`) excludes `mailpit` (`postgres`, `migrate`, `db-grants`, `api`, `proxy`, `worker`).
  - Unsetting `MAILER_HOST` fails fast at `compose config`: `required variable MAILER_HOST is missing a value: set MAILER_HOST (your SMTP host)`.
  - `deploy/smoke.sh https://localhost:8443` without `SMOKE_MAILPIT_URL` skips register/verify/login, checks `/_readiness` (200) and `/api/v1/events` (200), and passes (`SMOKE PASSED`).
  - `SMOKE_MAILPIT_URL=http://localhost:18025 deploy/smoke.sh https://localhost:8443` passes all 6 steps (`SMOKE PASSED`).
- **Transport guard & image/log hygiene:**
  - Running `api` with `ALLOW_INSECURE_LOCAL_TRANSPORT=false` in local config (`MAILER_TLS=none`) refuses to boot with exit code `1`: `refusing to boot in production with insecure transport: MAILER_TLS=none sends mail in cleartext`.
  - `/usr/app/config` inside the `api` image contains only `production.yaml` (no `development.yaml` or `test.yaml`).
  - 12 rapid `POST /api/v1/auth/login?probe=QSLEAK2` requests triggered `429` (`401 401 401 401 429 429 401 429 429 429 429 429`); `0` occurrences of `QSLEAK2` appeared in `docker compose ... logs proxy`.
- **`deploy/release.sh --local` (cold + warm):**
  - Added cold-start `pg_loco_queue` bootstrap in step `2/6` (`if [ -z "$previous" ]`) so `doctor` queue ping passes on a fresh empty DB while preserving the 14.6 check-before-restart ordering on warm upgrades.
  - Cold run after `down -v` (`previous api image: none`): all 6 steps passed (`SMOKE PASSED`, `release b72b283 done`).
  - Immediate warm re-run (`previous api image: event-platform:b72b283`): all 6 steps passed (`SMOKE PASSED`, `release b72b283 done`), followed by `down -v`.

## ws-B

- **Rust gate:** `cargo fmt --all -- --check` clean; `cargo clippy --workspace --all-targets -- -D warnings` clean; `cargo test --workspace` passed **119 unit + 455 integration**, 0 failed (integration `361.35 s`), including `production_yaml_enforces_json_logging_and_safe_flags` (`src/transport.rs`) and 4 integration tests in `tests/requests/ops_report.rs`. (Subsequent edits touched only `deploy/restore.sh` and `deploy/docker-compose.prod.yml`.)
- **`review-a` m11 (`loco_queue` grants & `search_path`):**
  - Cold `deploy/release.sh --local`: ran `deploy/postgres/roles.sql` and `deploy/postgres/harden.sql` (`REVOKE / REVOKE / DO`), `3/6 doctor` passed, `6/6 SMOKE PASSED`.
  - `psql -U app_owner < deploy/monitoring/queries.sql` succeeded across all 6 queries, including `FROM pg_loco_queue` (`queue_completed = 1`) without schema qualification.
  - Added the `QUEUE_URL` invariant note (`app_queue` vs `app_owner`) in `docs/runbooks/stuck-outbox.md` and `docs/runbooks/go-live-checklist.md`.
- **`task ops_report`:** ran `api task ops_report` against the live `--profile local` prod DB -> single-line JSON `"healthy":true,"breaches":[]` and `ops_report finished`, exit code `0`.
- **Backup & restore live drill (`deploy/backup.sh`, `deploy/restore.sh`):**
  - `deploy/backup.sh`: dumped `event_platform` -> `deploy/backups/event_platform_20261114T085030Z.dump` (**46,425 bytes**, `2 s`, `TABLE public events` verified in `pg_restore -l`).
  - `deploy/restore.sh`: recreated `event_platform_restore`, restored `public` as `app_owner` and `loco_queue` as `app_queue`, re-applied per-DB `search_path` and `/opt/harden.sql`, asserted section 19.3 SQL invariants = `0|0|0|0`, and ran `check_registration_counters`, `outbox_sweep`, `email_notification_sweep`, and `ops_report` against `event_platform_restore` (`RESTORE DRILL PASSED` in **12 s** RTO). Temporary dump deleted afterwards.
- **100% JSON stdout logs & secret/PII scan:**
  - Removed plain `println!` from 5 tasks (`outbox_sweep`, `email_notification_sweep`, `complete_past_events`, `purge_history`, `check_registration_counters`) and passed `--no-banner` to `api` and `worker` in `deploy/docker-compose.prod.yml`.
  - After `SMOKE_MAILPIT_URL=http://localhost:18025 deploy/smoke.sh https://localhost:8443` and scheduler ticks (`outbox_sweep finished`, `email_notification_sweep finished`, `auth email job finished`): `api` = **59 lines, non-JSON = 0**; `worker` = **12 lines, non-JSON = 0**; zero secrets/emails/tokens matched.
- **Runbooks:** added `docs/runbooks/{failed-emails,stuck-outbox,db-restore,release,go-live-checklist}.md`, followed by `down -v`.

### ws-B review fixes

Findings of `.agents/tasks/phase6/review-b.md` (commit `83029f2`).

- **MAJOR-1 (restore gate):** `deploy/restore.sh` now runs `outbox_sweep` and `email_notification_sweep` first, then hard-gates only on the three data-integrity invariants (counter drift, published-without-outbox, speaker-without-profile). The expired-lease count is printed with a NOTE and does not fail (design 12.5). `ops_report` runs with `allow_degraded:true`. `docs/runbooks/db-restore.md` section 2 explains what PASSED means and which breaches are expected on restored data.
- **MAJOR-2 (queue failures):** `queue_failed_gt_0` became `queue_failed_1h_gt_3` (status `failed` and `updated_at` within 1 h, more than 3). The 30-day count is the informational `queue_failed_total`. Same change in `deploy/monitoring/queries.sql`. Runbook Case C was rewritten with `jobs retry` / `jobs purge --status failed --max-age N` (flags checked with `--help`, then run against the drill DB).
- **m11:** the snapshot SQL moved to `src/services/ops.rs`; the task only prints and decides the exit code. A missing `pg_loco_queue` is the `queue_table_missing` breach in production only.
- **m12:** tests for below-threshold values (5-min outbox, exactly 5 % email failures, 3 recent failed jobs), an old failed job not breaching, recent failed jobs breaching, and assertions on the serialised `OpsSummary` (no PII).
- m1 (env pass-through, no secrets on argv), m2 (`umask 077`), m3, m4, m5, m6, m7 (refuse when `DB_HOST` is not `postgres`), m8, m9, m13, m14 fixed in scripts and docs; m10 documented in `go-live-checklist.md`. On this Windows host the `0600` mode of dumps is not observable (NTFS); `umask 077` is for the Linux host.

Commands and results (prod stack `--profile local`, cold volume):
- `deploy/release.sh --env-file deploy/.env.prod.local --local`: exit 0, `SMOKE PASSED` 6/6.
- `deploy/backup.sh` then `deploy/restore.sh <dump>` (baseline): `19.3 invariant counts ... = 0|0|0|0`, `ops_report` `healthy:true`, `RESTORE DRILL PASSED ... in 13s`.
- **Probe A** (outbox row `processing`, lease expired 15 min) and **Probe B** (one `failed` pg_loco_queue job 2 days old) in one dump: counts `0|0|0|1`, NOTE lines printed, `ops_report` printed `breaches:["expired_outbox_leases_gt_0"]`, with `queue_failed_1h:0, queue_failed_total:1` (no queue breach), `RESTORE DRILL PASSED ... in 13s`, exit 0.
- `ops_report` on the restored DB without `allow_degraded`: old failed job alone does not breach. After inserting 4 fresh failed jobs: `breaches` gains `queue_failed_1h_gt_3`, exit non-zero.
- `jobs purge --status failed --max-age 1 --environment production` removed only the 2-day-old failed job (failed 5 to 4); `jobs retry --environment production` reported `4 job(s) moved back to the queue`.
- `docker compose --profile local ... down -v`: stack and volume removed; dumps under `deploy/backups/` deleted.
- Gate: `cargo fmt --all -- --check` clean; `cargo clippy --workspace --all-targets -- -D warnings` clean; `cargo test --workspace`: unit 119 passed / 0 failed / 1 ignored, integration 459 passed / 0 failed in 373 s.

## ws-C

All results below are from runs on 2026-11-14 against image `event-platform:1bfef14`; full numbers in `docs/load-test-report.md`.

- **Files:** `deploy/loadtest/{run.sh,seed.sql,reads.js,contended_registration.js,publish_fanout.js}`, `docs/load-test-report.md`, V11 benchmark `argon2id_release_timing` (`#[ignore]`) in `src/services/identity.rs`.
- **`run.sh` hardening before the run:** k6 pinned by digest; `JWT_SECRET`/`PGPASSWORD` exported and passed as `-e NAME` (no value on any command line); `trap` restores the default proxy limits on exit.
- **Gate (tree = `800e0ec`'s parent + the WS-C files, before WS-B fixes):** fmt clean, clippy clean, `cargo test --workspace` 119 unit (1 ignored) + 455 integration passed, 0 failed (367.63 s). The WS-B fix worker then re-ran it on `800e0ec` + WS-C tree: 119 + 459 passed (373 s).
- **`deploy/loadtest/run.sh --env-file deploy/.env.prod.local`** (cold: it ran `release.sh --local --skip-smoke` first), exit 0, `LOADTEST SUITE PASSED`:
  - reads: 145,941 req, 0 failed, p95 13.30 ms;
  - contended: 201 × 25, 409 × 25, 5xx 0, p95 67.16 ms;
  - fan-out: start 111 ms, 60 recipients created at 216 ms;
  - DB `25|25|60|0|0|0`; `ops_report` `healthy:true`.
- **V11:** `$argon2id$v=19$m=19456,t=2,p=1`, release median 51.34 ms (min 45.44, max 55.68, n=10). Decision: keep Loco defaults.
- **`cargo audit`:** 0 vulnerabilities, 1 allowed warning (RUSTSEC-2024-0449). **`cargo deny check`:** all four ok.
- **Proxy checks (default limits, after the run):** HSTS/nosniff/frame/CSP present, `Server: nginx` without version; 8080 → 301 HTTPS; CORS allows only `FRONTEND_ORIGIN`; 12 logins → `401×5, 429×7`; `doctor` all three checks green.
- **Open points for WS-D:** no `Referrer-Policy`; `X-Frame-Options: sameorigin`; health allow-list and per-IP limits depend on the VM preserving client source IPs (Docker Desktop NAT makes host traffic look like `172.x`, so `/_ping` etc. answer 200 from the host here).
- **Cleanup:** `down -v`; prod stack down.

### ws-C review fixes

`review-c.md` (on `df4b2e0`): CHANGES_REQUESTED, 1 MAJOR + 9 MINOR. Fixed by the orchestrator:
- **MAJOR-1 (no production guard or teardown):** `run.sh` refuses unless `MAILER_HOST=mailpit` (verified: exit 2 with a non-Mailpit host), runs in its own Compose project `event-platform-loadtest` (own volume; refuses `event-platform-prod`), and tears down with `down -v` unless `--keep` (verified: 0 loadtest volumes left). `seed.sql` aborts when a seeded address belongs to a non-seed account (verified in a rolled-back transaction on the dev DB: `RAISE EXCEPTION … refusing`, 0 rows left). Report and go-live checklist §6 reworded (optional, before real data exists, Mailpit copy of the env file).
- **m1** `checks: ['rate==1']` in all three scripts; **m2** fan-out clock starts before the publish request; **m3** report states the JWT shortcut and small dataset; **m4** report states the image contents; **m5** psql uses `-h postgres` (password + TLS rules exercised; seed and checks passed); **m6** `+x` on `run.sh`, `backup.sh`, `restore.sh`; **m7** seed outbox payload is `{"event_pid": …}` like the app and the DB check asserts exactly `25|25|60|0|0|0`; **m8** V11 decision marked as a proposed deviation pending owner sign-off (record in design 7.6 / 18.3 at integration); **m9** report and checklist §4 say `set_real_ip_from` comes first, plus a source-IP check.
- **Re-run** (`deploy/loadtest/run.sh --env-file deploy/.env.prod.local`, exit 0, `LOADTEST SUITE PASSED`): reads 149,572 req, 0 failed, p95 12.77 ms; contended 201×25 / 409×25 / 5xx 0, p95 64.09 ms; fan-out start 331 ms, created 437 ms; DB `25|25|60|0|0|0`; `ops_report` healthy; project torn down.

## ws-D app fixes

App-code fixes for `docs/security-review.md` (deploy-side items SEC-04/09/10/11 and the nginx part of SEC-01/02/08 are another worker's).

- **SEC-02** `identity::change_password`: a locked account answers `401 invalid_credentials` before any Argon2 work; a wrong `current_password` calls the same atomic `record_failed_login` as `login` (outside any row lock, so the 5.6/7.10.1 lock order is unchanged). Tests (`tests/requests/security_fixes.rs`): `wrong_current_password_counts_as_a_failed_login_and_locks_the_account`, `failures_below_the_limit_do_not_lock_and_a_good_change_still_works`.
- **SEC-03** `valid_json.rs`: `single_line*`, `multi_line*` helpers (strip controls; multi-line keeps `\n`, `\r\n` to `\n`; NUL rejected, mapped to `400 validation_failed` code `contains_nul` on the field, by `ValidJson`/`OptionalValidJson`/`ValidQuery`). Applied to every free-text DTO field (names, titles, descriptions, venue fields, timezone, online_url, speaker_id, headline, bio, motivation, expertise items, link label/url, notes, reasons, `q`); `normalized_email` rejects NUL. Reasons and notes use single-line as the review says. Auth mails (verification and password reset) now greet "Xin chào," without the name. Tests: `nul_in_free_text_is_validation_failed_not_500` (one case per free-text field), `control_characters_are_stripped_and_newlines_kept_in_multiline_fields`, unit tests in `valid_json.rs`, `mailers::auth::tests::user_supplied_name_is_never_echoed_in_auth_mails`.
- **SEC-05** `PageParams.page` max 1,000,000: test `huge_page_is_validation_failed_not_a_panic`.
- **SEC-01 (app part)** `config/production.yaml` `secure_headers.overrides` (strict CSP, Referrer-Policy, X-Frame-Options DENY, COOP). Test `transport::tests::production_secure_headers_are_strict` loads the real production config and drives Loco's `SecureHeaders` layer on a socket. `Cache-Control: no-store` left to nginx.
- **SEC-06** `src/request_log.rs` replaces Loco's `logger` in `client_ip::middleware_stack` (same slot and enable switch): span has `http.path`, no query, no User-Agent, keeps `request_id`. Test `request_log_has_the_path_but_no_query_string_and_no_user_agent`. Email link format unchanged.
- **SEC-07** `settings::production_findings`/`enforce_production`, called from `after_context`: JWT secret decodes to at least 64 bytes, unsubscribe secret at least 32 (production constant; the general floor stays 16), `https://` frontend URL, CORS origins `https://` and not `*`; messages carry no values. Unit tests per rule in `settings.rs`; the production-yaml test also passes. `deploy/.env.prod.local` lengths checked only: JWT 88 chars base64 (64 bytes), unsubscribe 48, https URLs.
- **SEC-08** `identity.rs`: process-wide `Semaphore` (2 x cores, min 2) around hash and verify; 5 s wait, then `503` (existing `Retry-After` layer adds the header). Test `argon2_gate_bounds_concurrency_and_answers_503`.
- **Gate:** fmt clean; clippy `-D warnings` clean; `cargo test --workspace`: unit 133 passed / 0 failed / 1 ignored, integration 465 passed / 0 failed in 359 s.

## ws-D deploy fixes

Cold volume (`down -v`), then `deploy/release.sh --env-file deploy/.env.prod.local --local`. Final run ended `SMOKE PASSED`.

| SEC | Change | Proof (run live) |
|---|---|---|
| 01 | `Cache-Control: no-store` on `/api/` (and on the 429 page) from `deploy/nginx/api-headers.conf`, included per location together with HSTS | `curl -skD- https://localhost:8443/api/v1/events` and `/api/v1/nope`: one `Strict-Transport-Security: max-age=15552000; includeSubDomains`, one `Cache-Control: no-store`; 429 page has HSTS + no-store + Retry-After; `/` has HSTS; app CSP (`script-src 'self'`), `Referrer-Policy: no-referrer`, `X-Frame-Options: DENY` still present. |
| 02 | `location = /api/v1/me/password` on the `auth` zone | 8 rapid POSTs: `401 x6` then `429 429` |
| 04 | health allow-list defaults to `127.0.0.1/32` (extra `allow` is a duplicate, so unset = loopback only); `limit_req zone=api` on the health location; `.env.prod.example` opt-in + IPv4 / `userland-proxy` notes; go-live checklist line extended | `/_ping`, `/_health`, `/_readiness` via `https://localhost:8443` all `403`; in-container `wget https://127.0.0.1/_readiness` ok; `api` and `proxy` healthy. `deploy/smoke.sh` now expects 403 on `/_readiness` (override `SMOKE_HEALTH_EXPECT`). |
| 08 | `mem_limit`/`pids_limit` (env-overridable): api 768m/1024, worker 512m/512, proxy 128m/256, migrate 256m/256; postgres unlimited | `docker inspect`: api 805306368/1024, worker 536870912/512, proxy 134217728/256 |
| 09 | networks `edge` (proxy, api) and `backend` (api, worker, postgres, mailpit, migrate, db-grants, doctor); proxy `no-new-privileges`, `cap_drop ALL` + CHOWN/SETUID/SETGID/NET_BIND_SERVICE, `read_only` + tmpfs (/tmp, /var/cache/nginx, /run, /etc/nginx/conf.d, /etc/nginx/certs); postgres `no-new-privileges`, `cap_drop ALL` + CHOWN/DAC_OVERRIDE/FOWNER/SETGID/SETUID | proxy: `nc -z postgres 5432` and `mailpit` fail (bad address), `nc` to postgres IP:5432 exit 1, `nc api 5150` ok; postgres starts, TLS + roles init fine |
| 10 | `deploy/postgres/20-pg-hba.sh` (first init): `local` scram; `hostssl` app_owner/app_runtime/app_queue; `hostnossl` and everything else reject; no TCP rule for the superuser. `backup.sh`/`restore.sh` drop `-h 127.0.0.1` (use the socket) | app_runtime `sslmode=disable`: "pg_hba.conf rejects ... no encryption"; app_runtime TLS `pg_stat_ssl.ssl = t`; superuser over TCP (host postgres and 127.0.0.1, TLS) rejected; superuser via socket ok. Existing volumes keep the old pg_hba (first-init only). |
| 11 | Mozilla intermediate `ssl_ciphers`, `ssl_prefer_server_ciphers off` | `openssl s_client -tls1_2`: `AES128-SHA` and `ECDHE-RSA-AES128-SHA` handshake failure; `ECDHE-RSA-AES128-GCM-SHA256` negotiated |

Gotcha found: `proxy_hide_header` in a location also drops the inherited server-level list, so the app's own HSTS leaked until `Strict-Transport-Security` was hidden in the same snippet.

Other checks: `backup.sh` + `restore.sh` -> `RESTORE DRILL PASSED`; `doctor` ok (production settings safe, DB and queue connect); `deploy/loadtest/run.sh --env-file deploy/.env.prod.local` -> `LOADTEST SUITE PASSED`. Everything started was torn down with `down -v`; dumps under `deploy/backups/` removed.


## Integration (v1.3)

Aligned deployment artifacts, CI, scripts, and local prod verification with `docs/SYSTEM_DESIGN.md` v1.3 (2026-11-15).

- **Build, CI, & Env alignment:**
  - `Dockerfile` (`frontend` Node 22 stage building `frontend/dist` into `debian:12-slim` runtime) & `.dockerignore`.
  - `docker-compose.yml`: added `minio`, `minio-init` (`event-platform-dev` / `event-platform-test`), and `miniodata`.
  - `deploy/docker-compose.prod.yml`, `deploy/.env.prod.example`, `.env.example`: added `STORAGE_BUCKET`, `STORAGE_REGION`, `STORAGE_ENDPOINT`, `STORAGE_ACCESS_KEY_ID`, `STORAGE_SECRET_ACCESS_KEY`, `STORAGE_PUBLIC_ORIGIN` (`deploy/.env.prod.local` updated locally with `STORAGE_ENDPOINT=` and `STORAGE_PUBLIC_ORIGIN=https://localhost:8443`).
  - `.github/workflows/ci.yaml`: added `frontend` job (`npm ci`, `npm run lint`, `npm test`, `npm run build`) and `Build frontend SPA assets` step in `test` job.
  - `.agents/HANDOFF.md`: rewritten for v1.3.
- **Script migration to v1.3:**
  - `deploy/restore.sh`: migrated section 19.3 invariant SQL to `event_participations` (`participation_type = 'attendee'` and `'speaker'`) and `events.approved_speaker_count` drift (`counter_drift|missing_outbox|speaker_count_drift|expired_leases`).
  - `deploy/loadtest/seed.sql`: migrated to `users.role = 'user'`, `events.created_by` = load-test admin, `event_participations`, `speaker_submissions`, `approved_speaker_count = 1` on the 20 read events, removed `speaker_profiles` insert, updated FK-safe cleanup order (`speaker_submission_files` → `speaker_submissions` → `event_participations` → `events`).
  - `deploy/loadtest/run.sh`, `reads.js`, `publish_fanout.js`: migrated verification SQL to `event_participations` / `speaker_count_drift`, switched read mix third branch to `GET /api/v1/events/{pid}/program`, and switched fan-out trigger to `POST /api/v1/admin/events/{id}/publish`.
- **Static & Compose checks (`2026-11-15`):**
  - `cargo fmt --all -- --check`: pass (0 diffs).
  - `cargo clippy --all-targets -- -D warnings`: pass (0 warnings).
  - `bash -n deploy/restore.sh deploy/loadtest/run.sh deploy/release.sh deploy/smoke.sh deploy/backup.sh`: pass (exit 0).
  - `docker compose config --quiet` (root, `deploy/.env.prod.example`, and `--profile local --env-file deploy/.env.prod.local`): pass (exit 0).
- **Live `--profile local` production verification (`2026-11-15`):**
  - `bash deploy/release.sh --env-file deploy/.env.prod.local --local` (Git Bash `mingw64/bin` first on `PATH`, `MSYS_NO_PATHCONV` unset): built `event-platform:3a495eb`, ran migrations through `m20261305_000001_contract_legacy_speaker`, ran `harden.sql`, `3/6 doctor` passed all 3 checks (`production settings: safe`, `DB connection: success`, `postgres queue: queue connection: success`), started `worker`/`api`/`proxy`, `6/6 SMOKE PASSED` (`/_readiness` `403`, `POST /api/v1/auth/register` `202`, verification mail in Mailpit, `POST /api/v1/auth/verify-email` `200`, `POST /api/v1/auth/login` `200`, `GET /api/v1/events` `200`).
  - SPA proxy check: `GET https://localhost:8443/` = `200` (441 bytes); `GET https://localhost:8443/events` = `200`.
  - `bash deploy/backup.sh --env-file deploy/.env.prod.local`: `deploy/backups/event_platform_20261115T060807Z.dump` (61,421 bytes, 2 s).
  - `bash deploy/restore.sh deploy/backups/event_platform_20261115T060807Z.dump --env-file deploy/.env.prod.local`: `outbox_sweep` (`marked: 0`), `email_notification_sweep` (`marked: 0`), `19.3 invariant counts (counter_drift|missing_outbox|speaker_count_drift|expired_leases) = 0|0|0|0`, `check_registration_counters` (`mismatches: 0`), `ops_report` (`healthy: true`, `breaches: []`, `registration_counter_drift: 0`, `approved_speaker_count_drift: 0`, `published_without_outbox: 0`) → `RESTORE DRILL PASSED: database 'event_platform_restore' verified in 15s (integrity invariants 0; expired_leases=0, informational)`.
  - `deploy/loadtest/seed.sql` live verification against `event_platform_restore`: `seed_pass_1=OK`, `seed_pass_2_idempotent=OK`; SQL invariant check returned `20|20|0|0|0`. (Full k6 benchmark was not re-run in this pass.)
  - Cleanup: deleted `deploy/backups/event_platform_20261115T060807Z.dump`; `docker compose --profile local --profile tools -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod.local down -v` succeeded with 0 remaining `event-platform-prod` containers or volumes.

## Final Closeout (v1.3 + P6-R)

Completed final Phase 6 + P6-R closeout across waves (#46–#64, 2026-11-15):

- **SQL, DB hardening & repository hygiene (`#46`):**
  - `frontend/.gitignore`: ignores `dist`/`dist/`.
  - `deploy/monitoring/queries.sql`: Query 6 replaces legacy `speaker_without_profile` with `approved_speaker_count_drift` (`event_participations` `speaker`/`approved`); added Query 8 (`stale_pending_uploads`, `unpurged_ended_files_1h`, `unpurged_ended_files_24h`, `file_ownership_or_key_violation`, `overdue_retention_active_files`). Verified against `event_platform_development` (`ON_ERROR_STOP=1`, exit 0, all drift/invariant columns `0`).
  - `deploy/postgres/harden.sql`: revokes `DELETE` on `speaker_submission_files` and freezes `speaker_applications`, `speaker_profiles` (`REVOKE INSERT, UPDATE, DELETE FROM app_runtime`).
  - `docs/SYSTEM_DESIGN_v1.3_REVIEW.md`: prepended historical baseline status note (`3a495eb`). Superseded at `ce151f1`: the note no longer claims closure; the per-finding status table (documentation resolved vs implementation gap open) lives in that file and in `docs/IMPLEMENTATION_BACKLOG_v1.3.md`.
- **CI MinIO service (`#55`, `.github/workflows/ci.yaml`):**
  - Added `services.minio` (`minio/minio`, `command: server /data`, `MINIO_ROOT_USER`/`MINIO_ROOT_PASSWORD=minioadmin`, port `9000:9000`, healthcheck `mc ready local`), `STORAGE_*` env vars, and `Create MinIO test bucket` (`minio/mc` creating `local/event-platform-test`) before `cargo test --workspace`. Validated with PyYAML `yaml.safe_load`.
- **Live MinIO integration suite (`#51`, `tests/requests/submission_files.rs`, `tests/requests/mod.rs`):**
  - Verified `web-source-minio-1` + `web-source-minio-init-1` (`event-platform-dev` / `event-platform-test` buckets, `cors_allow_origin=*`), preflight `OPTIONS` `204`, signed `Content-Type` `403` mismatch enforcement, and **7/7** live MinIO tests (`minio_live_full_lifecycle_pdf_and_pptx_end_to_end`, `minio_cors_preflight_and_signed_content_type_enforcement`, `minio_authorization_bola_and_admin_download_access`, `minio_missing_magic_and_size_mismatch_rejections`, `minio_invalid_credentials_permission_denied_and_probe`, `minio_unavailable_endpoint_and_signing_failure`, `minio_cleanup_task_probes_expires_pending_and_purges_real_objects`), leaving `local/event-platform-test` empty.
- **Extended smoke, 5-scenario k6 suite, prod drills & load-test report (`#47`, `#56`):**
  - `deploy/smoke.sh`: extended with checks 7–11 (`GET /`, `GET /events` SPA, `GET /api/v1/does-not-exist` JSON `404`, `GET /api/v1/events/.../program`, optional `SMOKE_RUN_STORAGE_PROBE=1`).
  - Live prod verification (`event-platform:3a495eb` with `deploy/.env.prod.local`, gitignored): `release.sh --local` exit 0; `smoke.sh` passed **10/10** active checks (check 11 skipped intentionally due to dummy `STORAGE_ENDPOINT=""`); live Postgres check as `app_runtime` failed with `ERROR: permission denied` on `DELETE FROM speaker_submission_files WHERE false` and `INSERT INTO speaker_applications DEFAULT VALUES`; live HTTPS security headers verified (`HSTS`, CSP `connect-src 'self' https://localhost:8443`, `Referrer-Policy: no-referrer`, `X-Frame-Options: DENY`, `COOP: same-origin`, `Cache-Control: no-store` on `/api/*`); `backup.sh` (`61,418 bytes`, 3s) + `restore.sh` applied `/opt/harden.sql`, `0|0|0|0`, `check_registration_counters` (`0`), `ops_report` (`healthy: true`), **`RESTORE DRILL PASSED`** in 15s.
  - Full 5-scenario k6 rerun (`bash deploy/loadtest/run.sh --env-file deploy/.env.prod.local`): `reads.js` `122,571` reqs (`2,042.37/s`, p95 `20.86 ms`), `contended_registration.js` (`201`×25/`409`×25, p95 `105.77 ms`), `contended_speaker_approval.js` (`200`×5/`409`×5 `speaker_limit_reached`, p95 `53.90 ms`), `file_upload_lifecycle.js` (`100/100` checks, `status_500=0`, `local_api` 90 reqs p95 `16.10 ms`, 10 `/complete` S3 WAN `503` ~`1.07–1.09 s`), `publish_fanout.js` (`fanout_start_ms=651 ms`, `fanout_created_ms=756 ms`, 60 recipients); DB `25|25|5|5|60|0|0|0`, `ops_report` `healthy: true`, **`LOADTEST SUITE PASSED`**; updated `docs/load-test-report.md` (preserving 2026-11-14 baseline in §5). Zero leftover prod/loadtest containers or volumes; `deploy/backups/` empty.
- **Docs, runbooks & security review alignment (`#48`, `#60`):**
  - Updated `docs/SYSTEM_DESIGN.md` (metadata, §0.1, §0.9, §0.10, §16.2, §16.4 M1–M5, §16.5 P6-R, §18.2 Q8/Q44, §18.3 V18–V26), `docs/security-review.md` (updated control table incl. V11 `§5` ref + **v1.3 + P6-R Security Delta Review**), `docs/runbooks/db-restore.md` (§2/§5 object storage backup/PITR/orphan sync + Query 8), and `docs/runbooks/go-live-checklist.md` (§1 `STORAGE_*` removing obsolete `FRONTEND_ORIGIN`, §7 bucket ACL/CORS/IAM/CSP/probe).
- **Final full verification gate (`#63`, `#64`, Windows `CC`/`CXX` unset for MSVC `aws-lc-sys`):**
  - Frontend: `npm run lint` clean, `npm test` (`Test Files 4 passed`, `Tests 13 passed` in 5.47s), `npm run build` clean (`2139` modules, 1.96s).
  - Backend: `cargo fmt --all -- --check` exit 0; `cargo clippy --all-targets -- -D warnings` exit 0; `cargo test --workspace` **`863 passed; 0 failed; 1 ignored`** (`src/lib.rs`: 147 passed / 1 ignored `argon2id_release_timing`, `tests/mod.rs`: 404 passed incl. 7/7 live MinIO tests, `tests_e2e/main.rs`: 312 passed); `local/event-platform-test` & `local/event-platform-dev` buckets empty.
  - Security & Config: `cargo audit` (526 deps / 1,509 advisories, 0 vulns, 1 allowed warning `RUSTSEC-2024-0449`), `cargo deny check` (`advisories ok, bans ok, licenses ok, sources ok`), `docker compose config --quiet` (dev + prod `--profile local`), 11 migrations on `event_platform_development` + `deploy/monitoring/queries.sql` (`ON_ERROR_STOP=1`, 0 drift / 0 Query 8 invariants). Note: `deploy/.env.prod.local` stays gitignored.

## Post-`ce151f1` v1.3 Remediation & Verification Log (2026-11-15)

Following the documentation acceptance review at baseline `ce151f1`, the v1.3 & Phase 6 remediation backlog (`BL-01..BL-17` / `V27–V53`, `F01–F12`, `V52`) was implemented in the working tree on `main` and verified **after the final code edit**:

| Check | Exact Scope & Conditions | Observed Result |
|---|---|---|
| `cargo fmt --all -- --check` | Workspace formatting check | Exit `0` |
| `cargo clippy --workspace --all-targets -- -D warnings` | Workspace clippy with `-D warnings` | Exit `0` |
| `cargo test --lib` | Unit tests (debug build) | Exit `0` — **`153 passed; 0 failed; 1 ignored`** (`services::identity::tests::argon2id_release_timing`, `17.05s`) |
| `cargo test --test mod -- --test-threads=1` | Integration suite against Docker PostgreSQL 17 (`55432`) & local MinIO (`9000`, incl. STS Policy B without `s3:ListBucket`) + Mailpit | Exit `0` — **`442 passed; 0 failed; 0 ignored`** (`442.61s`) |
| `cargo test --test mod requests::submission_files::minio_slow_put_spanning_expiry_and_grace_purge_behavior -- --nocapture --test-threads=1` | Slow-PUT timing diagnostic on local MinIO (NOT AWS S3) | Exit `0` (`9.05s`): `25 MiB (26214400 bytes) PUT=393ms, complete_upload=40ms (ttl=600s, grace=3600s)` |
| `cargo test --test e2e -- --test-threads=1` | E2E matrix (`tests_e2e/`) against Docker PostgreSQL 17 & local MinIO | Exit `0` — **`312 passed; 0 failed; 0 ignored`** (`144.00s`) |
| `bash deploy/rehearsals/test_m5_gate_and_release.sh` | Real PostgreSQL 17 DDL/queries + host script checks for `deploy/m5_gate.sh` (`TC-MIG-05 a..h`, incl. 3 tamper cases) & `deploy/release.sh --maintenance` (`TC-MIG-09`), with **stubbed `docker compose` CLI** | Exit `0` (all assertions passed; does **not** substitute for live multi-container Docker Compose cutover log) |
| `frontend`: `npm run lint`, `npm test -- --run`, `npm run build` | ESLint, Vitest component/lib tests, Vite production bundle | Exit `0` (`4` test files, **`24 passed`**, `6.91s`; build `1.21s`) |
| PostgreSQL `EXPLAIN (ANALYZE, BUFFERS)` | `ix_event_participations_user_event` (`btree (user_id, event_id, participation_type)`) from `m20261306_000001_add_participation_user_event_index.rs` | Index Scan using `ix_event_participations_user_event` (`Planning Time: 3.342 ms`, `Execution Time: 0.034 ms`) |

**External / Decision Boundaries Still Pending:**
- **Live AWS S3:** `V27` (retry/404 behavior under real S3), `V28` AWS S3 leg (Policy B without `s3:ListBucket`), and `V35` AWS S3 WAN max-PUT behavior remain **Pending** (all local checks ran against MinIO / mock HTTP server).
- **Release Argon2 benchmark (`V11`):** `argon2id_release_timing` remains `#[ignore]` in debug `--lib`.
- **Live multi-container Compose cutover (`V51`):** `test_m5_gate_and_release.sh` uses a stubbed `docker compose` CLI; full multi-container stop-before-migrate transcript against a running older image remains **Pending** operational rehearsal.
- **Open Product & Risk Decisions:** `Q47`, `Q48`, `Q49`, `Q50`+`Q39`, `Q51` (DB audit part / `V53`), and `Q44` / `ADR-022` / `V26` (`Risk Acceptance Proposed`).
