# Event Platform backend

Rust backend on [Loco](https://loco.rs) 1.3.1 (pinned `=1.3.1`), PostgreSQL 17 and a PostgreSQL-backed job queue.
The design is in [`docs/SYSTEM_DESIGN.md`](docs/SYSTEM_DESIGN.md) (v1.2).

## Prerequisites

- Rust 1.95.0 (`rust-toolchain.toml`; verified on host `x86_64-pc-windows-msvc`, CI uses Linux)
- Docker with Compose
- `sea-orm-cli` 2.0.x for `cargo loco db entities`: `cargo install sea-orm-cli --version "~2.0" --locked --no-default-features --features "codegen,sqlx-postgres,runtime-tokio-rustls"`

## Local startup

```powershell
docker compose up -d --wait        # PostgreSQL 17 and Mailpit
cargo loco db migrate              # also runs automatically on boot in development
cargo loco start --server-and-worker
```

Check it is up:

```powershell
Invoke-WebRequest http://localhost:5150/_ping
Invoke-WebRequest http://localhost:5150/_health
Invoke-WebRequest http://localhost:5150/_readiness
```

`cargo loco doctor` reports the queue as failed until the first boot has created the `pg_loco_queue` table.

## Ports and services

| Service | Address | Notes |
|---|---|---|
| API | http://localhost:5150 | `PORT` overrides |
| PostgreSQL | `localhost:55432` | user/password `loco`/`loco` (local only). Host port 55432 avoids a clash with a native PostgreSQL on 5432 |
| Mailpit SMTP | `localhost:1025` | |
| Mailpit UI and API | http://localhost:8025 | `/api/v1/messages` |

Databases (created by Compose on first start): `event_platform_development`, `event_platform_test`, `event_platform_test_queue`.
Reset everything with `docker compose down -v`.

## Tests

```powershell
docker compose up -d --wait
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

- `config/test.yaml`: `ForegroundBlocking` workers, stub mailer, database `event_platform_test` (recreated on every test boot, so tests run serially).
- `config/test_queue.yaml`: real `BackgroundQueue` on `event_platform_test_queue` with SMTP to a fake server on `127.0.0.1:2526` (queue and security tests).
- `TEST_QUEUE_DATABASE_URL`, `DATABASE_URL` and `MAILPIT_API_URL` override the defaults (see `.env.example`).

## Configuration

`config/{development,test,test_queue,production}.yaml`. Development and test values are fake and local only.
Production has no defaults for secrets or addresses (`DATABASE_URL`, `QUEUE_URL`, `CSRF_SECRET`, `UNSUBSCRIBE_TOKEN_SECRET`, `HOST`, `FRONTEND_URL`,
`MAILER_HOST`, `MAILER_USER`, `MAILER_PASSWORD`, `MAIL_FROM`, `MAIL_DOMAIN`, `STORAGE_*`) and refuses to boot when one is unset.
Run production with `LOCO_ENV=production`. `.env.example` lists every variable with placeholders; never commit a real `.env`.

## Production stack (one VM)

`Dockerfile` (one image), `deploy/docker-compose.prod.yml` (nginx proxy, `api`, `worker` + scheduler, one-off `migrate`, Postgres with the `app_owner` / `app_runtime` / `app_queue` roles), `deploy/release.sh` and `deploy/smoke.sh`. Mailpit is a **local-only** stand-in for SES, behind the Compose profile `local`.

```sh
cp deploy/.env.prod.example deploy/.env.prod.local   # fill in the secrets; git-ignored
# Local stack: also uncomment the "LOCAL ONLY" block of the env file (Mailpit, MAILER_TLS=none, ALLOW_INSECURE_LOCAL_TRANSPORT=true)
docker compose --profile local -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod.local up -d --build
SMOKE_MAILPIT_URL=http://localhost:18025 deploy/smoke.sh https://localhost:8443   # self-signed certificate, hence curl -k
deploy/release.sh --local                            # build, migrate, doctor, restart worker and api, smoke (local profile)
# Real VM: no --profile local, real SMTP values (MAILER_HOST has no default), deploy/release.sh
```

Host ports: proxy 8443 (HTTPS) and 8080 (redirects to HTTPS), Mailpit UI 18025 (local profile, loopback). Nothing clashes with the dev stack.

In production the app refuses to boot when `DATABASE_URL` / `QUEUE_URL` lack `sslmode=require|verify-ca|verify-full` or `MAILER_TLS=none`, unless `ALLOW_INSECURE_LOCAL_TRANSPORT=true` (local env file only).

The nginx rate limits and the health-endpoint allow-list assume nginx sees the real client address. Behind a cloud load balancer or CDN it sees the balancer's address: all clients then share one bucket and the health endpoints can become reachable from outside. Add `set_real_ip_from <LB CIDR>; real_ip_header X-Forwarded-For; real_ip_recursive on;` to `deploy/nginx/nginx.conf.template` and set `PROXY_HEALTH_ALLOW_CIDR`.

## Dependency checks

`cargo audit` and `cargo deny check` (config in `deny.toml` and `.cargo/audit.toml`; install with `cargo install --locked cargo-audit cargo-deny`).
On Windows with MSYS2 on PATH, install them with `cargo +stable-x86_64-pc-windows-gnu install ...` from outside the repo.

## CI/CD

- `.github/workflows/ci.yaml`: fmt, clippy (`-D warnings`), frontend lint/test/build, Rust test suite (PostgreSQL 17, Mailpit, MinIO), `cargo audit`, `cargo deny check`, Trivy container scan, and Playwright E2E on pull requests.
- `.github/workflows/deploy.yml`: continuous delivery on `main` via Docker Hub (`tqhung0105/fcajdn-page`) and a self-hosted production runner (`docs/CI_CD_PIPELINE.md`).
