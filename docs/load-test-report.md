# Phase 6 Load Test and Production Checks (WS-C)

Date: 2026-11-14. Release image built by `release.sh` from the tree at `df4b2e0` plus the uncommitted review-c fixes to `deploy/loadtest/` and the runbook (no app source change; `release.sh` warned that the tag `df4b2e0` contains them). Run with `deploy/loadtest/run.sh --env-file deploy/.env.prod.local`, which deploys a fresh stack in its own Compose project (`event-platform-loadtest`) and tears it down with `down -v` afterwards. A first run on image `1bfef14` (before the review-c fixes) gave the same picture: reads p95 13.30 ms, contended p95 67.16 ms, fan-out start 111 ms measured from the publish response.

**Caveat.** One laptop running Docker Desktop. The numbers show that the code paths and locking hold up under concurrency and that the 3.2 targets are met with a wide margin on this hardware. They are not a production sizing exercise: re-run the suite on the target VM before any real data exists (optional item in `docs/runbooks/go-live-checklist.md` §6). `run.sh` refuses to run unless `MAILER_HOST=mailpit`, uses its own Compose project and volume, and `seed.sql` aborts if a seeded address belongs to an account it did not create.

**What is not measured.** k6 signs JWTs directly, so login and Argon2 are not on the measured path (V11 is measured separately in §3). The read dataset is small (22 events), so every page is served from Postgres's cache; real latencies on a large table and a cold cache will be higher.

## 1. Environment

| Item | Value |
|---|---|
| Host | Windows 11 Pro, Intel i5-12450H (8C/12T), 32 GB RAM |
| Docker | Engine 29.7.2 (Docker Desktop); Linux VM with **4 vCPU, ~1.9 GiB RAM**, shared by every container and k6 |
| Stack | nginx (TLS 1.3) → `api` (`start`, HTTP/1.1 keepalive) → PostgreSQL 17.12; `worker` (`start --worker --scheduler`, 1 replica); Mailpit v1.33.1 as SMTP sink |
| Load generator | `grafana/k6:0.54.0@sha256:1f40432b…e755`, run inside the proxy's network namespace (`https://127.0.0.1`), so the TLS + proxy + app + DB path is measured |
| Overrides | Only `PROXY_API_RATE=10000r/s` and `PROXY_API_BURST=5000` during the k6 runs, so k6 measures the app and not nginx's 300 r/m per-IP limit. The project is torn down afterwards; the §4 proxy checks were run on the first (`1bfef14`) run with the default limits restored |
| Seed (`deploy/loadtest/seed.sql`, as `app_owner`) | 1 speaker with profile, 1 admin, 60 active verified users opted in to `event_published`, 20 published future events, 1 contended event (`capacity = 25`), 1 draft event for fan-out. Users have unusable dummy password hashes; k6 signs HS512 JWTs (`pid`, `exp`, `tv`) with the stack's `JWT_SECRET` |

## 2. k6 results

### A. Read mix (`reads.js`): design 3.2 p95 < 300 ms
- 20 VUs for 60 s: 40 % `GET /api/v1/events?page=1&page_size=20`, 40 % `GET /api/v1/events/{id}`, 20 % `GET /api/v1/speakers/{id}`.
- **149,572 requests (2,492.6 req/s), 0 failed, 100 % checks.**
- `http_req_duration`: avg 7.91 ms, median 7.61 ms, p90 11.48 ms, **p95 12.77 ms**, max 118.7 ms.
- **PASS** (thresholds `checks rate==1`, `http_req_failed rate==0`, `p(95)<300`, `p(99)<500`).

### B. Contended registration (`contended_registration.js`): p95 < 500 ms, no oversell
- 50 VUs, one `POST /api/v1/events/{id}/registrations` each, at the same moment, for 25 seats; each VU is a different user.
- **201 × 25, 409 `event_full` × 25, 5xx × 0, other × 0.**
- `http_req_duration`: avg 45.41 ms, median 47.19 ms, p90 60.45 ms, **p95 64.09 ms**, max 66.24 ms.
- DB afterwards: `events.registered_count = 25`, active registrations = 25, section 19.3 counter drift = 0. No oversell, no deadlock, no 500.
- **PASS.**

### C. Publish → fan-out (`publish_fanout.js`): fan-out start < 5 s
- Speaker publishes the draft; admin polls `GET /api/v1/admin/events/{id}/notification-summary` every 100 ms. The clock starts before the publish request.
- **`fanout_start_ms` = 331 ms** (outbox `processing`/`processed`); **`fanout_created_ms` = 437 ms** (`processed`, 60 recipients). The 100 ms poll interval bounds the resolution.
- After the Mailpit drain: `recipients_created = 60`; 19.3 checks `drift = 0`, `published_without_outbox = 0`, `speaker_without_profile = 0`.
- `task ops_report`: `healthy: true`, `breaches: []`, `email_sent_1h: 60`, `email_failed_1h: 0`.
- **PASS.**

Suite summary line: `loadtest DB verification … = 25|25|60|0|0|0` (asserted exactly), `LOADTEST SUITE PASSED`, teardown `down -v`, exit 0.

## 3. V11: Argon2id parameters and timing (design 7.6, 18.3)

- `loco_rs::hash::hash_password` uses `argon2 0.5` defaults. The PHC prefix is **`$argon2id$v=19$m=19456,t=2,p=1`** (19 MiB, 2 passes, 1 lane), which is the OWASP Password Storage Cheat Sheet's Argon2id baseline.
- Release-build timing on the host (`cargo test --lib --release argon2id_release_timing -- --ignored --nocapture`, test in `src/services/identity.rs`; 1 warm-up + 10 samples; Docker was busy at the same time): **min 45.44 ms, median 51.34 ms, mean 50.36 ms, max 55.68 ms.**
- **Assessment.** That is below design 7.6's 100–500 ms range. The parameters are the OWASP-recommended ones, and the design (11.1) says not to hand-roll hashing; Loco 1.3.1's `hash` module exposes no parameters, so raising the cost means replacing it with direct `argon2` calls. Brute force is bounded by the edge limit (10 r/m per IP, burst 5) and the 5-failure lockout. Hashing runs in `spawn_blocking`, so it does not stall the async runtime. **Proposed: keep the Loco defaults and record the deviation in design 7.6 / 18.3 V11 (pending the owner's sign-off).** Re-measure on the production VM; a 1–2 vCPU VM will be slower, not faster.

## 4. Automated security and hygiene checks

| Check | Result |
|---|---|
| `cargo audit` | 471 crates against 1,509 advisories: **0 vulnerabilities**. 1 allowed warning: `RUSTSEC-2024-0449` (`unsafe-libyaml 0.2.11`, unmaintained, transitive via `loco-rs 1.3.1`), listed in `deny.toml` |
| `cargo deny check` | `advisories ok, bans ok, licenses ok, sources ok` |
| HTTPS headers (`GET /api/v1/events`) | `Strict-Transport-Security: max-age=15552000; includeSubDomains`, `x-content-type-options: nosniff`, `x-frame-options: sameorigin`, CSP with `object-src 'none'`, `x-download-options`, `x-permitted-cross-domain-policies`, `x-xss-protection: 0`, `Server: nginx` (no version), no `X-Powered-By`, `x-request-id` |
| HTTP → HTTPS | `http://localhost:8080/api/v1/events` → `301` to `https://localhost:8443/api/v1/events` |
| CORS (`FRONTEND_ORIGIN=https://localhost:8443`) | Allowed origin → `access-control-allow-origin: https://localhost:8443`. Origin `https://evil.example.com` on GET and on a preflight → no `access-control-allow-origin` |
| Rate limit restored after the run | 12 rapid `POST /api/v1/auth/login` → `401 ×5`, then `429 ×7` |
| `doctor` (prod stack, `tools` profile) | `production settings: safe`, `DB connection: success`, `postgres queue: queue connection: success` |

### Points handed to WS-D (security review)
1. **No `Referrer-Policy`**, and `X-Frame-Options` is `sameorigin`, not `DENY` (Loco `secure_headers: github` preset). Design 11.7 should decide.
2. **Health allow-list on a real VM.** From the host, `/_ping`, `/_health` and `/_readiness` return 200 through the proxy, because Docker Desktop NATs host traffic to a `172.x` gateway inside the default `PROXY_HEALTH_ALLOW_CIDR=172.16.0.0/12`. On a Linux VM, Docker's iptables DNAT normally keeps the real client address, but any path that goes through `docker-proxy` instead (for example `"iptables": false`, or IPv6 published ports without `ip6tables`) makes every client appear as the bridge gateway. That would open the health endpoints and also collapse the per-IP rate limit into one bucket. Behind an L7 load balancer, `set_real_ip_from` must come first; only then does narrowing the CIDR to the LB range help (otherwise every client is the LB). Verify on the VM (go-live checklist §4).
3. Preflight requests from a disallowed origin still get `200` with `access-control-allow-methods`/`-headers` (but no allow-origin, so browsers block them). Harmless, noted for completeness.
