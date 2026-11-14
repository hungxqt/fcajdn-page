# Review: Phase 6 WS-A (commit `f27fefc`)

Reviewer: Opus (fresh context, read-only on source). Date: 2026-11-14.
Scope: PLAN.md P1-P5, P11 and the WS-A section; design 11.10, 11.12-11.17, 13.4-13.5, 14.1-14.7, 18.3 V7.

## Verdict: CHANGES_REQUESTED

The work is careful and most of it is right: secrets stay out of git, the image is minimal and non-root, nginx overwrites `X-Forwarded-For` and keys `limit_req` on the peer address, the role split is least-privilege, and the V7 `loco_queue` schema solution is sound. A4 reproduced cleanly. Two MAJOR findings block approval:

1. **nginx resolves the `api` upstream only once.** When the api container comes back with a new IP, the proxy serves 502 until someone restarts it by hand. I reproduced this.
2. **Mailpit and local mail settings are wired into the production deploy path.** On a real VM this weakens SMTP TLS and makes `release.sh`'s smoke step fail.

Both have small, concrete fixes.

## Evidence (what I ran)

| Check | Result |
|---|---|
| `git show f27fefc --stat` | 26 files, no key, cert, dump or env file. A grep of the diff for PEM headers, long base64 and literal passwords found nothing. Every secret value in `deploy/.env.prod.local` (keys `*PASSWORD`, `*SECRET`) was checked with `git grep -F` against `HEAD`: 0 hits. |
| `git check-ignore deploy/.env.prod.local` | Ignored by `.gitignore:22` (`.env.*`). |
| Line endings | `git ls-files --eol`: every deploy file, the `Dockerfile` and `.dockerignore` are `i/lf w/lf`. |
| `up -d --wait` (images `phase6-a`, clean volume) | All healthy in 24 s. `migrate` and `db-grants` exited 0. Published ports: only `127.0.0.1:8443/8080` (proxy) and `127.0.0.1:18025` (Mailpit UI). Postgres shows `5432/tcp` with no host binding; api has none. |
| `deploy/smoke.sh https://localhost:8443` | readiness 200, register 202, mail arrived, verify 200, login 200, events 200. `SMOKE PASSED`, exit 0. |
| `--profile tools run --rm --no-deps doctor` | `production settings: safe`, `DB connection: success`, `postgres queue: queue connection: success`, exit 0. |
| 12x `POST /api/v1/auth/login`, each with a different forged `X-Forwarded-For` | `401 x6`, then `429 x6`. Forged XFF does not reset the bucket. The 429 carries a JSON body, `Retry-After: 6` and HSTS. |
| `http://localhost:8080/api/v1/events?x=1` | `301`, `Location: https://localhost:8443/api/v1/events?x=1`. |
| HTTPS headers | `Server: nginx` (no version); HSTS `max-age=15552000; includeSubDomains` sent once; `x-content-type-options`, `x-frame-options` and CSP from the app; no `X-Powered-By`. |
| TLS | `--tls-max 1.1` fails (000). TLS 1.2 gives 200. `openssl s_client -tls1_1` in the proxy: "no protocols available". |
| Client IP (`LOG_LEVEL=debug` on api) | From the host with forged `XFF: 9.9.9.9` and `X-Real-IP: 8.8.8.8`: `client_ip 172.20.0.1, forwarded`. From inside the proxy with `XFF: 7.7.7.7`: `127.0.0.1, forwarded`. The forged values are never used. |
| Access log | A request with `?token=SECRETQ` and `Authorization: Bearer SECRETAUTH`: 0 log lines contain `SECRET`. |
| Error log | A rate-limited request with `?probe=QSLEAK` **was** logged: `limiting requests ... request: "POST /api/v1/auth/login?probe=QSLEAK HTTP/1.1"` (see m2). |
| Roles, psql over TLS (`pg_stat_ssl.ssl = t`), as `app_runtime` | `DROP TABLE users`: must be owner. `DELETE FROM users`, `TRUNCATE events`, `CREATE TABLE public.x`, `INSERT INTO seaql_migrations` and `SELECT` on `loco_queue.pg_loco_queue`: all denied. `SELECT` on users works. |
| Roles, as `app_queue` | `search_path = loco_queue`. `CREATE TABLE public.x` and `SELECT public.users`: denied. `pg_loco_queue` is in `loco_queue`, owned by `app_queue`. |
| Role attributes and ACLs | `rolsuper`, `rolcreaterole`, `rolcreatedb` and `rolbypassrls` are all `f` for the three roles. Database ACL: `app_runtime=c`, `app_queue=c` (no TEMP or CREATE). |
| Worker | JSON lines `outbox_sweep finished` and `email_notification_sweep finished` every minute. |
| **Upstream after the api IP changed** | Removed api, had a placeholder container take its old IP `172.20.0.4`, then `up -d --no-deps --wait api` (api now `.7`): proxy returned **`502 502 502`**. After `restart proxy`: 200. (MAJOR-1) |
| **`release.sh` step 2 with a new tag** (`IMAGE_TAG=39bcc25 docker compose --dry-run ... up -d --wait postgres mailpit`) | `Container event-platform-prod-postgres-1 Recreate`. (m1) |
| Teardown | `--profile tools down -v`: containers, network and volume `event-platform-prod_pgdata` removed. Only the dev stack and unrelated containers remain. |
| Gate | `cargo fmt --check` clean; `cargo clippy --workspace --all-targets -D warnings` clean; `cargo test --workspace`: **113 unit passed, 451 integration passed**, 0 failed (integration 359.9 s), including `requests::client_ip::rightmost_forwarded_for_is_the_resolved_client_ip`. |

## Findings

### MAJOR

**MAJOR-1: nginx caches the api's IP; a recreated api means indefinite 502s.**
`deploy/nginx/nginx.conf.template:18-21` and `deploy/release.sh:59-60`.

`upstream api_upstream { server ${PROXY_UPSTREAM}; }` is resolved once, when nginx loads its config. `release.sh` force-recreates `api` and then runs `up -d --no-deps --wait proxy`. That recreates the proxy only when its own config changed, which is true for a new SHA but false on the "idempotent" re-run of the same SHA. It is also false for any other api recreation: an env change, `up -d api`, or an operator fix.

When Docker hands the api a different IP, every request returns 502 until a manual proxy restart. The proxy healthcheck turns unhealthy, but nothing acts on it. Reproduced above.

Fix:
- Let nginx re-resolve. nginx OSS 1.27.3+ (the image is 1.28.3) supports this. Put `resolver 127.0.0.11 valid=10s ipv6=off;` at http level, and change the upstream to `upstream api_upstream { zone api_upstream 64k; server ${PROXY_UPSTREAM} resolve; keepalive 16; }`.
- Also, in `release.sh`, follow the api restart with `compose exec -T proxy nginx -s reload` or `up -d --no-deps --force-recreate --wait proxy`.
- Verify with the IP-squat test above: remove api, occupy its IP, bring api back, expect 200 without touching the proxy.

**MAJOR-2: Mailpit and local mail settings are part of the production deploy path.**

Files:
- `deploy/docker-compose.prod.yml:34`, `:65-78`, `:142`, `:156`
- `deploy/.env.prod.example:37-39`
- `deploy/smoke.sh:68-71`
- `deploy/release.sh:68-69`

Problems:
- `MAILER_HOST: ${MAILER_HOST:-mailpit}` gives the SMTP address a default. That defeats the rule stated in `config/production.yaml:3-4` and README ("no defaults for ... addresses ... refuses to boot when one is unset"). A forgotten `MAILER_HOST` boots, `doctor` says "safe", and every email fails.
- The `mailpit` service has no profile, and `api` and `worker` have a hard `depends_on: mailpit: service_healthy`. A real VM must therefore run Mailpit (with `MP_SMTP_AUTH_ACCEPT_ANY`) for the app to start. The checklist item "Mailpit is clearly local-only" is not met.
- The README workflow is "copy `.env.prod.example`, fill in the secrets". The example pre-fills `MAILER_HOST=mailpit`, `MAILER_PORT=1025` and **`MAILER_TLS=none`**. An operator who fills in only the `<placeholders>` gets cleartext SMTP. With SES that fails at AUTH; with a provider that allows plain AUTH, credentials and mail go in clear. Design 11.14 says "never `none` in production", and nothing flags it: `doctor` reports safe.
- `smoke.sh` registers a throwaway `smoke-…@example.com` whenever Mailpit answers on `localhost:18025`. On a real VM it always answers, because of the previous point. The app then sends a real verification mail through SES to `example.com`: in the SES sandbox that is rejected, and out of the sandbox it bounces and hurts sender reputation. The mail never reaches Mailpit, so step 6 of `release.sh` fails after the api has already been replaced.

Fix:
- Put `mailpit` under `profiles: ["local"]`. Make the `api` and `worker` dependencies `mailpit: {condition: service_healthy, required: false}` (Compose ≥ 2.20).
- Change `MAILER_HOST` to `${MAILER_HOST:?set MAILER_HOST}`.
- In `.env.prod.example`, ship the production mail values (`MAILER_HOST=<smtp host>`, `MAILER_PORT=587`, `MAILER_TLS=starttls`), with the Mailpit trio in a commented "local only" block (or a separate `deploy/.env.local.example`).
- Make the register-and-verify part of `smoke.sh` opt-in (`SMOKE_MAILPIT=1`, set by `release.sh` only when the `local` profile is active). By default, run readiness, events and the optional `SMOKE_EMAIL` login (design 14.6 step 6).
- Record the local invocation (`--profile local`) in the notes and README.

### MINOR

- **m1. `release.sh` restarts Postgres (and the proxy) on every new commit.** `deploy/release.sh:37,45,48`; `deploy/docker-compose.prod.yml:48,160`. The `postgres` and `proxy` images are tagged with the app's `IMAGE_TAG`, so a new SHA changes their image reference and `up -d --wait postgres mailpit` recreates the database container under the running api and worker (dry-run evidence above). Fix: give the infrastructure images their own stable tag (e.g. `INFRA_TAG`, or a fixed `event-platform-postgres:17.12-1`), and don't rebuild or retag them in every release.
- **m2. nginx's error log carries the query string.** `deploy/nginx/nginx.conf.template:10,16`. `limit_req_log_level warn` combined with `error_log ... warn` logs `request: "POST /api/v1/auth/login?probe=QSLEAK ..."` (verified), and upstream errors log the request line too. Tokens are in POST bodies today (11.11), so the impact is low, but 11.13 says no query strings. Fix: set `limit_req_log_level info` (below the `warn` threshold) and note in the runbook that the nginx error log may contain request lines.
- **m3. `.gitignore` doesn't cover certificates, keys or dumps.** `.gitignore:20-26`. P11 says never commit them, and WS-B will produce `pg_dump` files. Fix: add `*.pem`, `*.key`, `*.crt`, `*.p12`, `*.dump`, `*.sql.gz` and the backup directory WS-B uses (e.g. `deploy/backups/`).
- **m4. The runtime image ships `development.yaml` and `test.yaml`, which hold committed JWT and unsubscribe secrets.** `Dockerfile:32`. One wrong `LOCO_ENV`, or `--environment development` on any `run`, boots against the env-supplied production `DATABASE_URL` with a publicly known JWT secret. That means forgeable tokens. Fix: `COPY --from=builder /usr/src/config/production.yaml config/production.yaml`.
- **m5. No runtime guard against insecure transport in production.** `config/production.yaml:71,89,95`. `sslmode` lives only in the URL. A `DATABASE_URL` or `QUEUE_URL` without it gets sqlx's default `prefer` (opportunistic, downgradable), which happens on any platform that doesn't use this compose file. `MAILER_TLS=none` is accepted silently. The yaml comment "TLS cannot be turned off by accident" overstates the protection. Fix: a production-only check at boot (e.g. `Hooks::after_context`) that refuses `sslmode` other than `require`, `verify-ca` or `verify-full`, and `MAILER_TLS=none`, unless an explicit `ALLOW_INSECURE_LOCAL_TRANSPORT=1` is set. Only the local env file would set it. Add a test.
- **m6. Edge client-IP assumptions are undocumented.** `deploy/nginx/nginx.conf.template:13-14,68-73`. The rate limits and the health allow-list rely on `$remote_addr` being the real client. Two cases break that. With a cloud LB or CDN in front of nginx, `$remote_addr` is the LB's private address: every client shares one bucket, and `/_readiness` is reachable from the internet through the `10/8` and `172.16/12` allows. Docker's userland proxy (IPv6, or hairpin connections) has the same effect. Fix: a runbook or go-live step to confirm `$remote_addr` on the VM, with `set_real_ip_from <LB CIDR>; real_ip_header X-Forwarded-For; real_ip_recursive on;` guidance when an LB is added. Also narrow the health allow-list to the Docker network and loopback where possible.
- **m7. `client_ip.rs` hand-rolls stack insertion.** `src/client_ip.rs:54-61`. Loco 1.3.1 provides `MiddlewareStackExt::insert_before("remote_ip", ...)` with the same semantics (plus a warning when the name is missing). Use it, per the doctrine to "use the batteries". The module is otherwise justified and harmless: an infallible extractor, a debug-level event with only the IP, and correct ordering (inside `remote_ip`, inside the logger span, so `request_id` is attached). Optional: skip the extraction when `!tracing::enabled!(Level::DEBUG)`.
- **m8. `smoke.sh` fails when `SMOKE_EMAIL` is set and Mailpit is reachable.** `deploy/smoke.sh:65-71`. It re-registers the existing user (202, no mail), then waits 40 s and fails, or picks up an older verification mail and verifies with a stale token. Fix: register only when `SMOKE_EMAIL` is unset.
- **m9. Base images are pinned by tag, not digest.** `Dockerfile:10` (`rust:1.95.0-slim-bookworm`), `deploy/nginx/Dockerfile:3`, `deploy/postgres/Dockerfile:5`, compose `mailpit:v1.33.1`. Only the runtime `debian:12-slim` is pinned by digest. Optional: pin the rest by digest for reproducible releases.
- **m10. The api's queue pool is as large as the worker's.** `deploy/docker-compose.prod.yml:42`. `QUEUE_MAX_CONNECTIONS=5` is shared by api and worker, but 13.5 says the api only enqueues and should use 2-3. Fix: override it to 2 in the `api` service's environment.
- **m11. Hand-off for WS-B: consequences of the `loco_queue` schema.** `deploy/postgres/roles.sql:36-37`.
  - (a) `app_runtime` cannot read `pg_loco_queue`. The 10.10 monitoring queries and the `ops_report` task that count queued or failed jobs need `GRANT USAGE ON SCHEMA loco_queue` plus `ALTER DEFAULT PRIVILEGES FOR ROLE app_queue IN SCHEMA loco_queue GRANT SELECT ON TABLES TO <monitor role>`, or they must run as `app_queue`.
  - (b) `ALTER ROLE app_queue IN DATABASE ... SET search_path` is per database and is not part of `pg_dump`. A restore into a separate database must re-run it, and `pg_dump` must run as a role that can read `loco_queue`.
  - (c) Could Loco create `pg_loco_queue` in `public`? Not as `app_queue`: with no `CREATE` on `public` and a `search_path` of only `loco_queue`, every failure mode is closed ("permission denied" or "no schema has been selected"). It can happen through misconfiguration: if `QUEUE_URL` points at `app_owner` (the V7 fallback) or any role with `CREATE` on `public`. Loco's existence check (`information_schema.tables WHERE table_name = 'pg_loco_queue'`, unqualified and privilege-filtered) then doesn't see `loco_queue.pg_loco_queue`, so it silently creates a second queue in `public`, splitting the queue. Record this in the runbook: `QUEUE_URL` must always be `app_queue`.

## Items checked and accepted

- **Secrets.** Nothing committed. `.env.prod.example` holds placeholders for every secret. Compose uses `:?` for every secret. `production.yaml` has no default for any secret. `DB_SSLMODE` defaults to `require` everywhere. `MAILER_TLS` defaults to `starttls` in both yaml and compose (see MAJOR-2 and m5 for the gaps).
- **Image.** Multi-stage build with `--locked`, non-root uid 10001, a debian-slim runtime with `ca-certificates` only, no source and no toolchain. Templates are embedded via `include_dir!` in both mailers. `.dockerignore` excludes `target/`, `.git/`, `.agents/`, `.claude/`, `docs/`, `tests/`, `deploy/` and `.env*`.
- **nginx.**
  - Auth 10 r/m with burst 5 (`nodelay`), API 300 r/m (burst 50), matching 11.10. The key is `$binary_remote_addr`.
  - XFF is overwritten with `$remote_addr`, matching Loco `RightmostXForwardedFor`.
  - HTTP→HTTPS 301, a single HSTS header, TLS 1.2/1.3, `server_tokens off`.
  - The access log has no query string, headers or UA.
  - The self-signed cert is generated at start (not baked in), and a real mounted cert is honoured.
  - Health regex location with an allow-list. `/_readiness/` and `//_readiness` variants reach only the app's 404 or the restricted location.
- **`remote_ip`.** The configuration is safe given that no api port is published. The debug middleware is justified, harmless and correctly ordered (m7 is a style nit).
- **DB roles.**
  - `app_runtime` has DML only, plus sequence usage via default privileges for `app_owner`'s future tables (verified by the worker's `zz_probe`).
  - `DELETE` is revoked on the three tables in 11.15, and `seaql_migrations` is read-only.
  - `app_queue` is confined to `loco_queue`. No role is a superuser, and `PUBLIC` has no CREATE or TEMP.
  - Passwords come from env through `psql -v`, not interpolated into the shell.
  - The V7 deviation (own schema rather than "no CREATE") is well-founded: Loco runs `CREATE INDEX IF NOT EXISTS` at every boot, and Postgres checks schema `CREATE` first.
- **`doctor` as `app_owner`.** Accepted. Loco's check requires table ownership, and the runtime credentials are proven by `/_readiness` and the smoke test.
- **Compose.**
  - `worker` runs `start --worker --scheduler` with `replicas: 1`; `api` runs `start` only.
  - Ordering is postgres → migrate → db-grants → api/worker → proxy.
  - Healthchecks are present, and long-running services restart `unless-stopped`.
  - `read_only`, `cap_drop: ALL` and `no-new-privileges` are set on the app containers.
- **Scripts.** `set -euo pipefail`, LF line endings, and no secrets echoed (smoke redacts tokens). `release.sh` follows the 14.6 order: build → migrate (+ grants) → doctor → worker → api → smoke.

## Requested before re-review

MAJOR-1 and MAJOR-2 fixed. Then re-run A4: smoke through `release.sh` with the `local` profile, the IP-squat 502 test, and confirm that a stack without the `local` profile fails fast when `MAILER_HOST` is unset. m3 and m4 are cheap and should go into the same pass. m11 is for WS-B.

---

## Re-review (commit `b72b283`): APPROVED

Verified in plan-mode review & execution on `b72b283`:
- **MAJOR-1 fixed:** `deploy/nginx/nginx.conf.template` adds `resolver ${PROXY_RESOLVER} valid=10s ipv6=off`, `zone api_upstream 64k`, `server ${PROXY_UPSTREAM} resolve`; `deploy/release.sh` reloads `proxy` after restarting `api`. IP-squat test (`172.20.0.4` -> `172.20.0.7`) returned `200 200 200` after waiting 12 s without restarting `proxy`.
- **MAJOR-2 fixed:** `mailpit` moved to `profiles: ["local"]` (`required: false`), `MAILER_HOST` requires `:?`, `deploy/.env.prod.example` uses `MAILER_PORT=587` / `MAILER_TLS=starttls`, `deploy/smoke.sh` makes Mailpit opt-in via `SMOKE_MAILPIT_URL`, and `deploy/release.sh --local` starts `postgres mailpit` and runs cold/warm end-to-end cleanly.
- **m1–m10 fixed:** `INFRA_TAG` separation, `limit_req_log_level info` (0 query-string leaks on 429), `.gitignore` certs/keys/dumps/`deploy/backups/`, `production.yaml`-only image copy, `src/transport.rs` startup guard + unit tests, `PROXY_HEALTH_ALLOW_CIDR` + LB real-IP docs, `MiddlewareStackExt::insert_before`, `SMOKE_EMAIL` skip in `smoke.sh`, digest pins, and `API_QUEUE_MAX_CONNECTIONS=2`.
- **m11 (`loco_queue` schema grants/restore/monitoring):** Deferred to WS-B as planned.
