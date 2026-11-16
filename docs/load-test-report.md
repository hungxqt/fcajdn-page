# Phase 6 Load Test and Production Verification Report (v1.3 + P6-R)

Date: **2026-11-15**. Release image `event-platform:3a495eb` built by `deploy/release.sh` from `main` at `3a495eb` plus the v1.3 / Phase 6 closeout working tree (Vite 8.3.8 + React same-origin SPA `frontend/dist/` and Rust 1.95.0 release binary `event_platform-cli`). Executed via `deploy/loadtest/run.sh --env-file deploy/.env.prod.local` in an isolated Compose project (`event-platform-loadtest`) and torn down with `down -v` afterwards, alongside a full local production release, 10-check smoke suite, live `app_runtime` grant verification, and Postgres backup/restore drill (`event-platform-prod`).

**Caveat.** Benchmarks ran on a single local Docker Desktop host (shared 4 vCPU / ~1.92 GiB Linux VM running proxy, API, Postgres, worker, Mailpit, and k6). They validate concurrency safety, locking, outbox fan-out, and Phase 6 SLA compliance under contention rather than production capacity sizing; re-run `deploy/loadtest/run.sh` on the target VM before going live (`docs/runbooks/go-live-checklist.md` §6). `run.sh` refuses to run unless `MAILER_HOST=mailpit`, and `seed.sql` aborts if any seeded email belongs to a pre-existing non-seed user.

**What is not measured in k6.** k6 signs HS512 JWTs (`pid`, `exp`, `tv: 0`) directly with `JWT_SECRET`, so login and Argon2id hashing are excluded from the k6 hot path (Argon2id was measured separately in the 2026-11-14 V11 benchmark, §5). The read dataset (23 published events) fits in Postgres shared buffers; cold-cache latencies on larger datasets will be higher. Because `deploy/docker-compose.prod.yml` does not include a MinIO container and `deploy/.env.prod.local` leaves `STORAGE_ENDPOINT=""` with dummy `local-key` credentials, `POST .../complete` in `file_upload_lifecycle.js` calls public AWS S3 (`s3.us-east-1.amazonaws.com`) and fails closed with `503 service_unavailable`; full object-storage upload/verify/download/purge flows are covered separately by the live MinIO integration suite (§3).

---

## 1. Environment (2026-11-15)

| Item | Value |
|---|---|
| Host | Windows 11 Pro, Intel i5-12450H (8C/12T), 32 GB RAM |
| Docker | Engine `29.7.2` (Docker Desktop); Linux VM with **4 vCPU, `2,059,268,096` bytes (~1.92 GiB RAM)** shared by all containers and k6 |
| Stack | `nginx:1.28.3-alpine` (TLS) → `api` (`start`, HTTP/1.1 keepalive) → `postgres:17.12` (`sslmode=require`); `worker` (`start --worker --scheduler`, 1 replica); `axllent/mailpit:v1.33.1` |
| Load generator | `grafana/k6:0.54.0@sha256:1f40432b…e755`, inside the `proxy` container network namespace (`BASE_URL=https://127.0.0.1`), measuring TLS + nginx + app + Postgres |
| Proxy overrides | `PROXY_API_RATE=10000r/s` and `PROXY_API_BURST=5000` during `deploy/loadtest/run.sh` so k6 measures the app rather than nginx's per-IP edge rate limits |
| Seed (`deploy/loadtest/seed.sql` as `app_owner`) | `load-speaker` (with speaker profile), `load-admin`, 60 active verified users (`loaduser01`–`loaduser60`) opted in to `event_published`, 20 published read events (each with 1 approved speaker submission), contended registration event `9000-...0001` (`capacity = 25`), draft fan-out event `9000-...0002`, contended speaker approval event `9000-...0003` (`max_speakers = 5`, 10 pending submissions `b300-...0001`–`0010` from `loaduser01`–`10`), file upload lifecycle event `9000-...0004` (`speaker_materials_closes_at = now() + interval '10 days'`, 10 approved submissions `b400-...0001`–`0010` for `loaduser11`–`20`), and 23 settled `outbox_events` rows |

---

## 2. v1.3 k6 Benchmark Results (`deploy/loadtest/run.sh`)

### Summary Table

| Scenario | VUs / Config | Requests / RPS | Checks / Error Rate | Avg | Med | p(90) | p(95) | Max | Status |
|---|---|---|---|---|---|---|---|---|---|
| A. `reads.js` | 20 VUs, 60 s | 122,571 (`2,042.37/s`) | 100.00% (`122,571/122,571`), 0.00% failed | 9.63 ms | 8.08 ms | 17.65 ms | **20.86 ms** | 164.41 ms | **PASS** (`<300 ms`) |
| B. `contended_registration.js` | 50 VUs, 1 iter | 50 (`350.13/s`) | 100.00% (`50/50`), `201`×25 / `409`×25 / `5xx`×0 | 78.19 ms | 83.84 ms | 102.75 ms | **105.77 ms** | 112.55 ms | **PASS** (`<500 ms`) |
| C. `contended_speaker_approval.js` | 10 VUs, 1 iter | 10 (`145.98/s`) | 100.00% (`10/10`), `200`×5 / `409`×5 / `5xx`×0 | 43.27 ms | 45.54 ms | 53.72 ms | **53.90 ms** | 54.08 ms | **PASS** (`<500 ms`) |
| D. `file_upload_lifecycle.js` (`local_api` 90 reqs) | 10 VUs, 1 iter | 90 (`84.36/s` suite) | 100.00% (`100/100`), `status_500`=0 | 9.39 ms | 8.53 ms | 13.77 ms | **16.10 ms** | 42.75 ms | **PASS** (`<500 ms`) |
| D. `file_upload_lifecycle.js` (`complete` 10 reqs, S3 WAN) | 10 VUs, 1 iter | 10 (`complete_status_503`=10) | 100.00%, non-500 (`503`×10) | 1.07 s | 1.08 s | 1.09 s | **1.09 s** | 1.09 s | **PASS** (external S3) |
| E. `publish_fanout.js` (HTTP / poll) | 1 VU, 100 ms poll | 9 (`11.90/s`) | 100.00% (`3/3`), 0.00% failed | 5.12 ms | 4.13 ms | 7.17 ms | 10.43 ms | 13.69 ms | **PASS** (`start=651 ms`, `created=756 ms`) |

### A. Public Read Mix (`deploy/loadtest/reads.js`) — Design 3.2 `p(95) < 300 ms`, `p(99) < 500 ms`
- **Mix:** 40% `GET /api/v1/events?page=1&page_size=20`, 40% `GET /api/v1/events/{pid}`, 20% `GET /api/v1/events/{pid}/program` (API-16, replacing the removed v1.2 `/speakers/{id}` endpoint).
- **Results:** **122,571 requests (`2,042.37 req/s`)**, 927 MB received (`16 MB/s`), `0` failed requests (`0.00%`), `122,571/122,571` checks (`100.00%`).
- **Latencies:** `avg 9.63 ms`, `min 669.2 µs`, `med 8.08 ms`, `p(90) 17.65 ms`, **`p(95) 20.86 ms`**, `max 164.41 ms`.
- **Concurrency & bottlenecks:** Throughput (~2,042 req/s, slightly below the 2026-11-14 v1.2 read mix because `/program` returns joined speaker submission/profile JSON) is CPU-bound in the shared 4-vCPU Docker VM across TLS termination, JSON serialization, and cached Postgres index reads.

### B. Contended Registration (`deploy/loadtest/contended_registration.js`) — `p(95) < 500 ms`, zero oversell
- **Config:** 50 simultaneous VUs (`loaduser01`–`loaduser50`), 1 `POST /api/v1/events/00000000-0000-4000-9000-000000000001/registrations` each for `capacity = 25`.
- **Results:** **`status_201 = 25`**, **`status_409 = 25`** (`event_full`), `status_5xx = 0`, `status_other = 0`, `50/50` checks (`100.00%`).
- **Latencies:** `avg 78.19 ms`, `min 28.25 ms`, `med 83.84 ms`, `p(90) 102.75 ms`, **`p(95) 105.77 ms`**, `max 112.55 ms` (includes cold TLS handshakes: avg `16.57 ms`, p95 `31.36 ms`).
- **Concurrency & bottlenecks:** Requests serialize on Postgres `SELECT ... FOR UPDATE` on the single `events` row. Queue wait accumulates across the 50 concurrent waiters (`min 28.25 ms` to `max 112.55 ms`), cleanly preventing oversell (`registered_count = 25`, active `attendee` rows = `25`, `drift = 0`).

### C. Contended Speaker Approval (`deploy/loadtest/contended_speaker_approval.js`) — `p(95) < 500 ms`, zero speaker quota oversell
- **Config:** 10 simultaneous VUs authenticated as `load-admin`, each calling `POST /api/v1/admin/speaker-submissions/00000000-0000-4000-b300-000000000001..0010/approve` against `9000-...0003` (`max_speakers = 5`, 10 pending submissions).
- **Results:** **`status_200 = 5`** (`status: "approved"`), **`status_409 = 5`** (`speaker_limit_reached`), `status_5xx = 0`, `status_other = 0`, `10/10` checks (`100.00%`).
- **Latencies:** `avg 43.27 ms`, `min 20.67 ms`, `med 45.54 ms`, `p(90) 53.72 ms`, **`p(95) 53.90 ms`**, `max 54.08 ms`.
- **Concurrency & bottlenecks:** Transactions follow the global lock order (`events FOR UPDATE` → `event_participations FOR UPDATE` → `speaker_submissions FOR UPDATE`), enforcing `max_speakers = 5` with zero deadlocks (`approved_speaker_count = 5`, active approved speaker rows = `5`, `speaker_count_drift = 0`).

### D. File Upload Lifecycle (`deploy/loadtest/file_upload_lifecycle.js`) — `checks == 1`, `status_500 == 0`, `local_api p(95) < 500 ms`
- **Config:** 10 concurrent VUs (`loaduser11`–`loaduser20` owning `b400-...0001`–`0010`, plus `loaduser01` for BOLA testing; 100 requests total):
  1. Disallowed extension/MIME (`slides.exe`, `application/octet-stream`) → `400 validation_failed`.
  2. Oversize (`50,000,000` bytes > 25 MiB) → `400 validation_failed`.
  3. BOLA upload init by `loaduser01` → `404 not_found`.
  4. Five valid inits (`POST /api/v1/me/speaker-submissions/{subPid}/files`, `filename: "slides.pdf"`) → `201` with `file.id` and `upload.{method,url,headers,expires_at}` (`init #1` followed by `POST .../complete` without an uploaded object).
  5. Sixth init within 1 hour → `409 upload_limit_reached` (`max_upload_inits_per_hour = 5`).
- **Diagnosis of `.env.prod.local` dummy-storage timing:**
  - In an initial run with an unpartitioned `http_req_duration: ['p(95)<500']` threshold across all 100 requests, all `100/100` functional checks passed and `status_500 = 0`, while aggregate `p(95)` reached `1.14 s` (`med 13.97 ms`, `p(90) 184.35 ms`, `max 1.18 s`).
  - Cause: `deploy/.env.prod.local` configures `STORAGE_ENDPOINT=""` (`STORAGE_REGION=us-east-1`, `STORAGE_ACCESS_KEY_ID=local-key`), and `deploy/docker-compose.prod.yml` runs no MinIO service. Upload `init` signs presigned PUT URLs locally in memory, whereas `POST .../complete` invokes OpenDAL `stat()`, executing a real WAN TLS handshake and `HeadObject` against `https://s3.us-east-1.amazonaws.com` (AWS `403` → OpenDAL `PermissionDenied` → `503 service_unavailable`). Those 10 external calls (10% of requests) took `~1.07 s` each and dominated the `>= p(90)` tail.
  - `file_upload_lifecycle.js` therefore tags the 90 in-stack endpoints as `{ phase: 'local_api' }` (`'http_req_duration{phase:local_api}': ['p(95)<500']`) and isolates `complete` as `{ phase: 'storage_complete' }` (`storage_complete_duration_ms`), keeping `checks: ['rate==1']` and `status_500: ['count==0']` strict.
- **Measured results (full suite run):**
  - **`local_api` (90 reqs):** `avg 9.39 ms`, `min 2.71 ms`, `med 8.53 ms`, `p(90) 13.77 ms`, **`p(95) 16.10 ms`**, `max 42.75 ms` (**PASS**).
  - **`storage_complete_duration_ms` (10 reqs):** `avg 1.07 s`, `min 1.03 s`, `med 1.08 s`, `p(90) 1.09 s`, `p(95) 1.09 s`, `max 1.09 s` (`complete_status_503 = 10`).
  - **Aggregate `http_req_duration` (100 reqs):** `avg 116.22 ms`, `min 2.71 ms`, `med 9.78 ms`, `p(90) 142.41 ms`, `p(95) 1.08 s`, `max 1.09 s`; `status_500 = 0`; `100/100` checks (`100.00%`).

### E. Publish → Outbox Fan-Out (`deploy/loadtest/publish_fanout.js`) — `fanout_start_ms < 5 s`, `fanout_created_ms < 5 s`
- **Config:** 1 VU (`load-admin`) calls `POST /api/v1/admin/events/00000000-0000-4000-9000-000000000002/publish` and polls `GET /api/v1/admin/events/{pid}/notification-summary` every 100 ms until `outbox_status = 'processed'` with `recipients_created >= 60`.
- **Results:** **`fanout_start_ms = 651 ms`**, **`fanout_created_ms = 756 ms`** (`60` recipients), `3/3` checks (`100.00%`), `0/9` failed requests, HTTP `avg 5.12 ms`, `p(95) 10.43 ms`.
- **Concurrency & bottlenecks:** Dominated by the outbox worker's pickup cadence plus 100 ms k6 poll interval; all 60 notification emails drained to Mailpit cleanly within step 4's wait loop.

### F. Post-Load Database Invariants & `ops_report`
- **DB verification line:** `loadtest DB verification (cap_count|reg_rows|spk_cap_count|spk_approved_rows|fanout_recipients|drift|missing_outbox|speaker_count_drift) = 25|25|5|5|60|0|0|0` (exact match, exit 0).
- **`task ops_report`:** `healthy: true`, `breaches: []`, `outbox_pending: 0`, `outbox_processing: 0`, `outbox_failed: 0`, `email_pending: 0`, `email_sending: 0`, `email_sent_1h: 60`, `email_failed_1h: 0`, `queue_queued: 0`, `queue_failed_total: 0`, `registration_counter_drift: 0`, `approved_speaker_count_drift: 0`, `published_without_outbox: 0`.
- **Cleanup:** `LOADTEST SUITE PASSED`, project `event-platform-loadtest` torn down via `down -v`.

---

## 3. Live MinIO Object Storage Verification Note

In addition to the Compose load suite (where `.env.prod.local` has no local object-storage server), the full S3/MinIO upload lifecycle (`init`, `OPTIONS` CORS preflight, browser-style presigned `PUT` + `Content-Type` enforcement, `complete_upload` `stat()` + magic-byte inspection, `download-url` + byte-identical `GET`, active-file replacement, soft `DELETE`, `400 file_missing` / `file_signature_mismatch` / `file_size_mismatch`, `503` permission-denied/unavailable, and `submission_file_cleanup` `ProbeOutcome::Ok` + orphan object purge) is verified against a live `minio/minio` container in `tests/requests/submission_files.rs` (`cargo test --test mod submission_files`: **7 passed, 0 failed**, leaving zero leftover bucket objects). CI (`test` job in `.github/workflows/ci.yaml`) runs the `minio` service container alongside Postgres and Mailpit.

---

## 4. Production Release, Extended Smoke, Hardening, and Restore Drill (2026-11-15)

| Check | Result |
|---|---|
| `deploy/release.sh --env-file deploy/.env.prod.local --local` | Built `event-platform:3a495eb`, ran all migrations (`m20220101_000001_users` .. `m20261305_000001_contract_legacy_speaker`), applied `harden.sql`, `doctor` passed (`production settings: safe`, `DB connection: success`, `postgres queue: queue connection: success`) |
| `deploy/smoke.sh https://localhost:8443` (Checks 1–10; Check 11 skipped) | **10/10 passed**: `/_readiness` → `403`; register (`202`) → Mailpit token → verify (`200`) → login (`200`); `GET /api/v1/events` → `200`; `GET /` → `200` SPA; `GET /events` → `200` SPA; `GET /api/v1/does-not-exist` → `404 JSON not_found`; `GET /api/v1/events/00000000-0000-4000-8000-000000000000/program` → `404 JSON not_found` on fresh DB. `SMOKE_RUN_STORAGE_PROBE=1` skipped intentionally because `.env.prod.local` uses `STORAGE_ENDPOINT=""` dummy credentials |
| Live `app_runtime` privileges (`harden.sql`) | `DELETE FROM speaker_submission_files WHERE false` → `ERROR: permission denied for table speaker_submission_files`; `INSERT INTO speaker_applications DEFAULT VALUES` → `ERROR: permission denied for table speaker_applications` |
| Production HTTPS headers (`https://localhost:8443/` and `/api/v1/events`) | `Strict-Transport-Security: max-age=15552000; includeSubDomains`, `content-security-policy: default-src 'self'; script-src 'self'; connect-src 'self' https://localhost:8443; img-src 'self' data:; style-src 'self'; font-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'`, `referrer-policy: no-referrer`, `x-frame-options: DENY`, `cross-origin-opener-policy: same-origin`, `x-content-type-options: nosniff`, `x-download-options: noopen`, `x-permitted-cross-domain-policies: none`, `x-xss-protection: 0`, `Server: nginx`, `x-request-id`, and `Cache-Control: no-store` on `/api/v1/events` |
| `deploy/backup.sh` + `deploy/restore.sh` drill | Backup: `61,418 bytes` in `3s`. Restore into `event_platform_restore`: restored `public` + `loco_queue`, applied `/opt/harden.sql`, `outbox_sweep` (`marked: 0`), `email_notification_sweep` (`marked: 0`), 19.3 invariants `0\|0\|0\|0`, `check_registration_counters` (`mismatches: 0`), `ops_report allow_degraded:true` (`healthy: true`), **`RESTORE DRILL PASSED`** in `15s`. Temporary dump and Compose stacks removed afterwards |

---

## 5. Historical Comparison: Pre-v1.3 WS-C Baseline (2026-11-14, `df4b2e0`)

Preserved from the 2026-11-14 pre-v1.3 baseline run (`event-platform-loadtest` on `df4b2e0` + review-c fixes; hardware: same Windows 11 Pro / i5-12450H / 32 GB host, Docker Desktop 29.7.2, 4 vCPU / ~1.9 GiB VM):

- **Read mix (`reads.js`, v1.2 endpoints: 40% list, 40% detail, 20% `GET /api/v1/speakers/{id}`):** 149,572 requests (`2,492.6 req/s`), 0% failed, 100% checks; `http_req_duration`: avg 7.91 ms, med 7.61 ms, p90 11.48 ms, **p95 12.77 ms**, max 118.7 ms (PASS). First `1bfef14` run: p95 13.30 ms.
- **Contended registration (`contended_registration.js`):** 50 VUs, 25 capacity → `201`×25, `409 event_full`×25, 0 `5xx`; `http_req_duration`: avg 45.41 ms, med 47.19 ms, p90 60.45 ms, **p95 64.09 ms**, max 66.24 ms (PASS). First `1bfef14` run: p95 67.16 ms.
- **Publish → fan-out (`publish_fanout.js`, v1.2 speaker publish):** `fanout_start_ms` = 331 ms (first run: 111 ms), `fanout_created_ms` = 437 ms (`processed`, 60 recipients); DB verification `25|25|60|0|0|0`, `ops_report` `healthy: true`, `email_sent_1h: 60`, `email_failed_1h: 0` (PASS).
- **V11 Argon2id release timing (2026-11-14 host measurement; unchanged in v1.3):** `loco_rs::hash::hash_password` (`$argon2id$v=19$m=19456,t=2,p=1`, 19 MiB, 2 passes, 1 lane, `cargo test --lib --release argon2id_release_timing -- --ignored --nocapture`, 1 warm-up + 10 samples): **min 45.44 ms, median 51.34 ms, mean 50.36 ms, max 55.68 ms** (runs inside `spawn_blocking`, bounded by edge rate limits 10 r/m per IP burst 5 and 5-failure lockout). Re-measure on target production VM per `docs/runbooks/go-live-checklist.md`.
- **2026-11-14 WS-C hygiene & WS-D follow-up status:**
  - `cargo audit`: 471 crates, 0 vulnerabilities, 1 allowed unmaintained warning (`RUSTSEC-2024-0449` `unsafe-libyaml 0.2.11`); `cargo deny check`: passed.
  - `http://localhost:8080/api/v1/events` → `301` to `https://localhost:8443/api/v1/events`; 12 rapid `POST /api/v1/auth/login` → `401`×5 then `429`×7.
  - Header points handed to WS-D in 2026-11-14 (`No Referrer-Policy`, `X-Frame-Options: sameorigin`, CORS header behavior) were resolved in v1.3 (`referrer-policy: no-referrer`, `x-frame-options: DENY`, API CORS disabled in production per same-origin SPA `ADR-024`, confirmed in §4). Health endpoint CIDR note (`PROXY_HEALTH_ALLOW_CIDR` behind Docker bridge/LB) remains a target-VM checklist item in `docs/runbooks/go-live-checklist.md` §4.

---

## 6. v1.4 Approval-Based Registration Benchmarks (`V55`, `V57` Harness Updates)

The `deploy/loadtest/` harness has been updated for the v1.4 approval workflow (`seed.sql`, `reads.js`, `contended_registration.js`, new `contended_attendee_approval.js`, and `run.sh`):

| Scenario / Check | Workload & Seed (`deploy/loadtest/`) | Expected Pass Thresholds & Invariants | Live Host Compose Run Status |
|---|---|---|---|
| `contended_registration.js` (`TC-CON-06`) | 50 VUs (`loaduser01`–`50`), 1× `POST /api/v1/events/9000-...0001/registrations` with JSON `{ reason }` on `capacity = 25` | `status_201 == 50` (all `status: "pending"`, `registered_at: null`), `status_409 == 0`, `status_5xx == 0`, `p(95) < 500 ms`; DB `events.registered_count = 0`, `50` `pending` rows | Harness updated; execute `deploy/loadtest/run.sh` on Docker host to record live host metrics |
| `contended_attendee_approval.js` (`V55`, `TC-CON-07`) | 50 VUs alternating between `load-admin` (`8200-...0001`) and `load-admin2` (`8200-...0002`), concurrently calling `POST /api/v1/admin/registrations/{pid}/approve` for 50 seeded `pending` rows (`a500-...0001..50`) on event `9000-...0005` (`capacity = 25`) | `status_200 == 25` (`status: "registered"`), `status_409 == 25` (`event_full`), `status_5xx == 0`, `p(95) < 500 ms`; DB `registered_count = 25`, `25` `registered` + `25` `pending` | Harness created; execute `deploy/loadtest/run.sh` on Docker host for live Compose p95 (in-process PG 17 R2 service concurrency checks measured `TC-APP-09` / `TC-CON-07` `p95` under `450 ms`) |
| `reads.js` + `EXPLAIN (ANALYZE, BUFFERS)` (`V57`) | Adds authenticated `GET /api/v1/admin/events`, `GET /api/v1/admin/events/{pid}/registrations?status=pending`, and `GET /api/v1/admin/registrations?status=pending` when `JWT_SECRET` is provided, plus post-load `EXPLAIN (ANALYZE, BUFFERS)` in `run.sh` | `checks == 1`, `http_req_failed == 0`, `p(95) < 300 ms`, `p(99) < 500 ms`; indexed scans using `ix_event_participations_pending_queue` / `ix_event_participations_event_type_status` | Harness updated; run `deploy/loadtest/run.sh` against Docker Compose stack before target-VM cutover |
| Step 5 DB & `19.3.6` gate (`run.sh`) | Asserts 12-field DB check (`0\|50\|25\|25\|25\|5\|5\|60\|0\|0\|0\|0`) + `ops_report` after Mailpit drain | `0` registration drift, `0` speaker drift, `0` missing outbox, `0` post-cutover orphan `attendee` rows | Automated in `deploy/loadtest/run.sh` |
