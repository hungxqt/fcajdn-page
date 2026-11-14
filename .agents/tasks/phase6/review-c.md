# Review: Phase 6 WS-C (commit `df4b2e0`)

Reviewer: Opus (fresh context, read-only on source). Date: 2026-11-14.
Scope: PLAN.md P9, P10 and the WS-C section; design 3.2, 6.11, 7.3, 7.6, 10.5, 11.1, 11.7, 11.10, 11.16, 18.3 V11, 19.3. No Docker and no cargo build/test/clippy in this review (the stack and test DB are owned by another agent), so the load run itself was checked against its raw logs, not re-run.

## Verdict: CHANGES_REQUESTED

The measurement work is sound:
- The forged JWT is exactly what the app accepts.
- The contended scenario really races: 50 requests in flight within about 100 ms against a row-locked counter.
- Thresholds encode the 3.2 targets.
- Every number in the report and the notes matches `target/run/loadtest.log` and `target/run/v11-bench.log`.
- `cargo audit` and `cargo deny` reproduce.

One MAJOR finding blocks approval. The report tells the operator to re-run the suite on the target VM before go-live, but `run.sh` and `seed.sql` have no non-production guard and no teardown, and the seed upserts by email. On the go-live database this leaves public benchmark events and an active admin behind, sends 60 real emails to undeliverable addresses, and can promote a pre-existing account to admin. The fix is small.

## Evidence (what I ran)

| Check | Result |
|---|---|
| `git show df4b2e0 --stat` | 9 files: 5 under `deploy/loadtest/`, the report, a test module in `src/services/identity.rs`, notes and PROGRESS. No env file, key, cert or dump. |
| Secrets in the diff | `deploy/.env.prod.local` is git-ignored. All 6 `*PASSWORD*`/`*SECRET*` values in it were checked with `grep -F` against `git show df4b2e0`: 0 hits. The only addresses are the intended `loadtest.local` dummy domain (plus the commit author/trailer). No PEM headers. |
| Line endings and modes | `git ls-files --eol`: every new file is `i/lf w/lf`. `deploy/loadtest/run.sh` is mode `100644`, while `release.sh` and `smoke.sh` are `100755` (m6). |
| `target/run/loadtest.log` vs report §2 and notes | Reads: 145,941 req, 2,431.81 req/s, 0 failed, avg 8.11 / med 7.76 / p90 11.89 / **p95 13.3** / max 185.08 ms. Contended: `status_201` 25, `status_409` 25, 5xx 0, other 0, avg 52.2 / med 53.49 / p90 65.26 / **p95 67.16** / max 69.78 ms. Fan-out: `fanout_start_ms` 111, `fanout_created_ms` 216. DB line `25\|25\|60\|0\|0\|0`. `ops_report` `healthy:true`, `email_sent_1h:60`, `email_failed_1h:0`. `LOADTEST SUITE PASSED`, `exit=0`. **All match.** The log also shows `release.sh` warning "working tree has uncommitted changes; the image is tagged 1bfef14 but contains them" (m4). |
| `target/run/v11-bench.log` vs report §3 | `$argon2id$v=19$m=19456,t=2,p=1`, n=10, min 45.44 / median 51.34 / max 55.68 / mean 50.36 ms, release profile, exit 0. **Matches.** |
| `target/run/test-wsC.log` vs notes gate | 119 passed / 1 ignored (`argon2id_release_timing`), integration 455 passed in 367.63 s. **Matches.** |
| JWT forged by k6 vs the app | Loco 1.3.1 `auth/jwt.rs`: the key is the STANDARD-base64-decoded secret, `alg` is fixed to HS512, the signature is over `b64url(header).b64url(claims)`, and claims are `{pid, exp, ..flatten}`. The k6 code uses `b64decode(secret,'std')`, header `{typ:'JWT',alg:'HS512'}`, `rawurl` segments and an `hmac('sha512', …, 'base64rawurl')` signature, so it matches byte for byte. `CurrentUser` (`src/extractors/current_user.rs:43-48`) requires `tv == users.token_version` (seed sets 0, k6 sends 0) and a non-suspended account. It still loads the user from the DB on each request, so only login is bypassed (m3). |
| `cargo audit` (re-run) | 1509 advisories, 471 crates, 0 vulnerabilities, 1 allowed warning `RUSTSEC-2024-0449` (`unsafe-libyaml 0.2.11`), allowed in `deny.toml:9`. **Matches report.** |
| `cargo deny check` (re-run) | `advisories ok, bans ok, licenses ok, sources ok`, exit 0. **Matches.** |
| Host hardware | `Win32_Processor`: 12th Gen Intel Core i5-12450H; RAM 31.6 GiB. **Matches.** The Docker VM size, engine version, image digests, and the proxy/CORS/429 checks in §4 were not re-verified (no Docker). |
| Loco `secure_headers` presets (`loco-rs-1.3.1/src/controller/middleware/secure_headers.json`) | `github` has `X-Frame-Options: sameorigin` and no `Referrer-Policy`; `owasp` has `deny` and `no-referrer`. Report §4 point 1 is accurate. |
| Lockout and `spawn_blocking` claims (report §3) | `config/production.yaml:135` `login_max_failed_attempts: 5`. `src/services/identity.rs:49,56` hash and verify run in `spawn_blocking`. **Accurate.** |
| Seed vs schema | FKs from the migrations: `email_notifications`→events/outbox, `event_registrations`→events, `outbox_events` has none. The delete order (notifications, outbox, registrations, events) is FK-safe, and users are never deleted. Dedupe key `event.published:<id>` matches `src/services/events.rs:636`. Outbox `payload` differs from the app's (m7). |

## Findings

### MAJOR

**MAJOR-1: The load suite has no non-production guard or teardown, yet the report asks operators to run it on the go-live VM.**
- `docs/load-test-report.md:5` ("re-run the suite on the target VM before go-live (`docs/runbooks/go-live-checklist.md`)").
- `deploy/loadtest/run.sh:46-52`.
- `deploy/loadtest/seed.sql:60-66, 105-111, 135-140`.

`run.sh` accepts any `--env-file`. It always adds `--profile local`, and it calls `release.sh --local` when the api is down. It seeds whatever database the compose `postgres` service holds, and it never cleans up. Run on the target VM with the real env file, as the report instructs, the go-live database is left with:
- 21 published, publicly listed "Benchmark Talk" / "Contended Seat Workshop" events, plus one more published by the fan-out step;
- an **active admin** (the seeded loadtest admin address, fixed pid, predictable `api_key`) and 61 other active, verified accounts;
- 60 `event_published` emails sent through the real provider (SES) to undeliverable `.local` addresses. That is the bounce/reputation problem review-a MAJOR-2 raised for `smoke.sh`.

Also, `ON CONFLICT (email) DO UPDATE SET role = 'admin', status = 'active', email_verified_at = COALESCE(...), token_version = 0` leaves `password` untouched. If anyone has already registered that address (registration accepts it, verification just never arrives), the seed turns their account into a verified admin that logs in with their own password. Before go-live the exposure is small, but nothing stops a later run.

The go-live checklist the report cites has no load-test item (`grep -i load docs/runbooks/go-live-checklist.md`: no hits).

Fix (small):
1. **Guard in `run.sh`.** Refuse to run unless `env_val MAILER_HOST` is `mailpit`, or an explicit `--allow-non-local` is given. With that flag, require that the target DB has no users outside the loadtest pid ranges (`SELECT count(*) FROM users WHERE pid::text NOT LIKE '00000000-0000-4000-%'` = 0), i.e. a scratch database.
2. **Seed safety.** Abort the seed if any row in the `loadtest.local` domain exists with a pid outside `00000000-0000-4000-8%`. For example, put a `DO $$ … RAISE EXCEPTION … $$` before the inserts, or use `ON CONFLICT (email) DO UPDATE … WHERE users.pid = EXCLUDED.pid` and assert the row count.
3. **Teardown.** Add `deploy/loadtest/teardown.sql`, which deletes in FK order: notifications, registrations, outbox and events for the loadtest pids, then `speaker_profiles`, `notification_preferences` and the users with the loadtest pid prefixes. Run it from `run.sh` after the assertions (or on an opt-out flag) and document it.
4. **Docs.** Change report §Caveat to "re-run on the target VM against a scratch database, before real data, then tear down". Add that line to `go-live-checklist.md`.

### MINOR

- **m1. Thresholds can pass with no data, and `check()`s never fail a run.** `deploy/loadtest/publish_fanout.js:33-37`, `contended_registration.js:32-38`, `reads.js:12-15`. In k6, a `Trend` threshold whose sink is empty passes (an empty trend's `p(95)` is 0). Suppose fan-out doesn't start within the ~16 s polling loop, or never reaches 60 recipients. Then `fanout_start_ms`/`fanout_created_ms` get no sample, the `'fanout started'` and `'outbox processed …'` checks fail silently, and k6 exits 0. Today `run.sh`'s DB assertion catches most of these cases. The k6 script alone does not enforce the 5 s target, though. Likewise, a 409 that isn't `event_full`, or a 3xx on a read, only fails a check. Fix: add `checks: ['rate==1']` to all three `thresholds`. Optionally add a `Counter` `fanout_started` with `count==1`.
- **m2. The fan-out timer starts after the publish response.** `deploy/loadtest/publish_fanout.js:53-59`. `t0` is taken after `http.post` returns, so the publish request itself (~5-9 ms here) is excluded. The worker can also start before `t0`, since enqueue happens inside the handler. Design 3.2 measures "from publish". Fix: take `t0` before `http.post`. In the report, state that the result is bounded by the ~100 ms poll interval.
- **m3. The report doesn't spell out what the forged JWT takes off the hot path, or how small the dataset is.** `docs/load-test-report.md:16`, §2. Login is never called. The Argon2id verify (~50 ms of CPU each, per §3) and the `auth` limit zone are therefore not part of any measured request, and the contended p95 does not include a login burst. The read mix runs over 21 published events and 62 users (`page=1` only), so the list query is trivially small. Both points are fine for what P9 asks, but say them in the caveat.
- **m4. Image provenance.** `docs/load-test-report.md:3`, `.agents/tasks/phase6/verification-notes.md:33`. The log shows that the image tagged `1bfef14` was built from `1bfef14` plus the uncommitted WS-C tree. The only Rust change is a `#[cfg(test)]` module, so the binary is functionally `1bfef14`, but the report should say so. `run.sh:54-57` also silently reuses whatever api image is already running. Echo `IMAGE_TAG` and the image ID under test.
- **m5. The `PGPASSWORD` pass-through is not exercised.** `deploy/loadtest/run.sh:68-71, 96, 104`. `psql -h 127.0.0.1` runs inside the stock-based postgres container, and `deploy/postgres/` does not touch `pg_hba.conf`. Stock initdb defaults give loopback `trust`, so the seed would succeed without the password, and the notes' claim that the secret is passed correctly is unproven (I could not confirm live without Docker). The approach is also tied to the compose `postgres` service and does not work against managed Postgres. Fix: either connect through the service network name (`-h postgres`, which hits the scram `host all all all` rule), or note the limitation.
- **m6. `run.sh` is not executable in git.** `deploy/loadtest/run.sh` is mode `100644`. The documented invocation `deploy/loadtest/run.sh --env-file …` fails with "Permission denied" on a fresh Linux clone (release/smoke are `100755`). Fix: `git update-index --chmod=+x deploy/loadtest/run.sh`. The same applies to `deploy/backup.sh` and `deploy/restore.sh`, which came from WS-B.
- **m7. Seed fidelity and the strictness of the assertion.** `deploy/loadtest/seed.sql:230` writes outbox `payload` `{"event_id": <bigint>}` where the app writes `{"event_pid": "<uuid>"}` (`src/services/events.rs:637`), and `fanout_upper_bound = 0`. The rows are `processed`, so nothing reads them today, but use the app's shape. `run.sh:130` accepts any recipient count ≥ 60. Since the seed creates exactly 60 opted-in users, require exactly `60`: more means the DB is not isolated, which ties in with MAJOR-1.
- **m8. The V11 decision overrides a design target; record it as a deviation.** `docs/load-test-report.md:46`. Design 7.6 says "mục tiêu 100–500 ms" (a *target*), but the report calls it a "rough estimate". 11.1's "Không tự viết hàm băm" forbids writing a hash function, not choosing Argon2 parameters. Keeping `m=19456,t=2,p=1` (the OWASP minimum) at ~51 ms is defensible, given the 10 r/m edge limit, the 5-failure lockout and `spawn_blocking`. Still, it is a design decision for the user, and integration must update 7.6 and 18.3 V11 to say so. The timing was taken on the native Windows host, not in the Linux image or VM. The report says "on the host", which is fine, but re-measure on the VM as stated. The test placement (`#[ignore]`, `#[cfg(test)]` in `services/identity.rs`, printing only the PHC parameter prefix) is fine.
- **m9. Report §4 point 2: the remedy is incomplete.** `docs/load-test-report.md:62`. The docker-proxy analysis is correct for Docker on Linux:
  - iptables DNAT preserves the source address;
  - `"iptables": false`, or IPv6 published ports without `ip6tables`, go through docker-proxy, so every client appears as the bridge gateway (inside `172.16.0.0/12`);
  - hairpin traffic from the VM itself does the same.

  "Narrow the CIDR to the LB range" is wrong on its own, though. Behind an L7 LB every public request arrives from the LB range, so the health endpoints stay open and the rate limit still collapses. Reword: with an LB, first configure `set_real_ip_from <LB CIDR>; real_ip_header X-Forwarded-For;` (as `deploy/nginx/nginx.conf.template:79` already says). Only then narrow the allow-list to the real health-checker source.

## Items checked and accepted

- **Contended scenario really races.** `per-vu-iterations`, with 50 VUs × 1 iteration, starts all VUs together. No explicit barrier exists, but the cold TLS handshakes spread starts by at most ~40 ms, while requests last 28-70 ms, and all 50 completed within ~100 ms (504 req/s). Registration serialises on the event row, so this exercises 6.11. The counter thresholds (`201==25`, `409==25`, `5xx==0`, `other==0`) partition every outcome, so they fail on any oversell or error. The DB assertion then checks `registered_count = 25 = active rows` and global drift 0 (19.3).
- **Thresholds vs 3.2.** Reads `p(95)<300` (plus `p(99)<500`), registration `p(95)<500`, fan-out `<5000`. A miss makes k6 exit 99, and `set -e` propagates it (but see m1 for the empty-sample case).
- **`run.sh` mechanics.**
  - `set -euo pipefail`; paths and arguments quoted.
  - `JWT_SECRET`/`PGPASSWORD` are exported and passed as bare `-e NAME`, never `NAME=value` on argv.
  - The k6 image is pinned by digest, and the script is piped on stdin (no bind mount, which fits the Docker Desktop caveat).
  - The `EXIT` trap is installed **before** the limits are raised and force-recreates the proxy without the override, so the defaults come back from the env file or compose. The report's 12-login check (`401×5, 429×7`) is consistent with the 10 r/m + burst 5 default being back.
  - The ERE `^25\|25\|[6-9][0-9]\|0\|0\|0$|^25\|25\|[1-9][0-9]{2,}\|0\|0\|0$` is correct: `\|` is a literal pipe, and it matches 60-99 or ≥100.
- **Seed.**
  - One transaction with `ON_ERROR_STOP`.
  - The FK-safe cleanup is scoped to fixed loadtest pids. Real v4 pids colliding with the `00000000-0000-4000-9…` prefixes is negligible.
  - It should be idempotent on re-run: events are deleted and re-inserted, users and preferences are upserted, and the profile uses `DO NOTHING`. Only the cold path ran (`DELETE 0`).
  - Dummy hashes are well-formed PHC strings with no known preimage.
  - Settled outbox rows keep 19.3 #2 at 0.
- **Report honesty.** Caveats name the single laptop, the 4 vCPU / ~1.9 GiB VM shared with k6, "not production sizing", and the only override. WS-D points 1 (`Referrer-Policy`, `sameorigin` from the `github` preset) and 3 (a disallowed-origin preflight gets 200 without `allow-origin`) are accurate. Point 2 is accurate apart from the remedy (m9).
- **P10.** `cargo audit` and `cargo deny` reproduce exactly. The header, redirect, CORS, rate-limit and `doctor` results are recorded, but this review did not re-verify them.

## Requested before re-review

Fix MAJOR-1: guard, seed conflict check, teardown, and the report/checklist wording. m1, m2, m6 and m7 are cheap and belong in the same pass. m8 needs the user's decision at integration (7.6 / 18.3 V11). No re-run of the full load test is needed for MAJOR-1. A cold run of `run.sh` (to show the guard and teardown work) plus `bash -n` and a dry check of the guard against a non-Mailpit env file are enough.

---

## Re-review (49badaa): APPROVED

Read-only, as before: no Docker and no cargo build/test. I checked `git show 49badaa` against each finding and compared every number in `docs/load-test-report.md` with `target/run/loadtest2.log` (re-run) and `target/run/loadtest.log` (first run). I also ran the two refusal paths of `run.sh` myself; both exit before any `docker` call. I took the `COMPOSE_PROJECT_NAME`-over-`name:` precedence from the coordinator's `docker compose config` check, and it is consistent with the log (`Volume event-platform-loadtest_pgdata Creating`).

### Evidence

| Check | Result |
|---|---|
| `run.sh --env-file <file with MAILER_HOST=email-smtp.example.invalid>` | `refusing: MAILER_HOST must be 'mailpit' …`, exit 2 |
| `COMPOSE_PROJECT_NAME=event-platform-prod run.sh --env-file <file with "MAILER_HOST=mailpit   # local\r">` | Passes the mailer guard (comment and CR stripped), then `refusing: the load test must not run in the real stack's Compose project`, exit 2 |
| `bash -n deploy/loadtest/run.sh` | OK |
| Git modes | `run.sh`, `backup.sh`, `restore.sh` are `100755` |
| `loadtest2.log` vs report §2 | Reads 149,572 req, 2,492.57 req/s, 0 failed, checks 100 %, avg 7.91 / med 7.61 / p90 11.48 / **p95 12.77** / max 118.7 ms. Contended 201×25, 409×25, 5xx 0, other 0, avg 45.41 / med 47.19 / p90 60.45 / **p95 64.09** / max 66.24 ms. Fan-out start 331 ms, created 437 ms. DB `25\|25\|60\|0\|0\|0`. `ops_report` healthy, `email_sent_1h` 60. `LOADTEST SUITE PASSED`. `Tearing down project event-platform-loadtest (down -v)`, `exit=0`. **All match.** `checks` now shows as a ✓ threshold in all three scripts. |
| First-run numbers quoted in the report header | 13.30 / 67.16 / 111 ms match `loadtest.log`. |
| Image provenance | The log shows `image is tagged df4b2e0 but contains them`. The report header now says this, and the uncommitted changes were limited to `deploy/loadtest/` and the runbook. |
| Seed in the re-run | `DO` (guard passed), then the same insert counts as before. `psql -h postgres` succeeded, so the password and TLS path over the network was used. |

### Per-finding status

| Finding | Status | Notes |
|---|---|---|
| MAJOR-1 | **Fixed** | `run.sh` refuses unless `MAILER_HOST=mailpit` (verified). It runs in its own project `event-platform-loadtest` with its own `pgdata` volume, refuses `event-platform-prod` (verified), always deploys fresh through `release.sh`, and tears down with `down -v` from an `EXIT` trap set before the deploy (`--keep` opts out). Because each run gets a fresh database, the leftover-data and promotion risks are gone. `seed.sql` also aborts if a seeded address has a non-seed pid; all seed pids match `00000000-0000-4000-8%`, so the guard is correct. Report caveat and go-live checklist §6 are reworded ("before any real data exists", Mailpit copy of the env file, never the production DB). See n1 for one remaining edge. |
| m1 | Fixed | `checks: ['rate==1']` in `reads.js`, `contended_registration.js` and `publish_fanout.js`. |
| m2 | Fixed | `t0` is taken before `http.post`. The report states the 100 ms poll resolution. |
| m3 | Fixed | New "What is not measured" paragraph: JWT shortcut, no login or Argon2 on the path, small cached dataset (22 events). |
| m4 | Fixed | Report header states the image contents. `run.sh` now always deploys a fresh image, so silently reusing a running image is no longer possible. |
| m5 | Fixed | `psql_owner` uses `-h postgres`. The seed and checks passed over that path. |
| m6 | Fixed | `+x` on all three scripts. |
| m7 | Fixed | Outbox payload is `{"event_pid": …}` like `src/services/events.rs:637`. The assertion is exactly `25\|25\|60\|0\|0\|0`. |
| m8 | Fixed (pending owner) | Report §3 now says "Proposed … record the deviation in design 7.6 / 18.3 V11 (pending the owner's sign-off)". It drops the "rough estimate" wording and correctly notes that Loco 1.3.1's `hash` uses `Params::default()` with no knob. The integration step must carry this through. |
| m9 | Fixed | Report §4 point 2 and a new checklist §4 item say `set_real_ip_from` comes first and add an external source-IP / separate-bucket check. |

### New finding

- **n1 (MINOR): the guards trust the inherited shell environment.** `deploy/loadtest/run.sh:37-47`.
  - **Project name.** `COMPOSE_PROJECT_NAME="${COMPOSE_PROJECT_NAME:-event-platform-loadtest}"` honours an inherited value, and only the literal `event-platform-prod` is refused. Suppose an operator who runs the real stack under a custom project name has that name exported. `run.sh` would then redeploy into the real project, seed it, and `down -v` its database volume.
  - **Mailer host.** The mailer guard reads `MAILER_HOST` from the env file. An exported `MAILER_HOST` in the shell takes precedence in Compose interpolation, so the guard can pass while Compose sends through the real provider.

  Nothing in the repo exports either variable (I grepped `deploy/`, the runbooks and the README), so this needs operator action and is not blocking. Fix:
  - Use a dedicated variable (e.g. `LOADTEST_PROJECT`, default `event-platform-loadtest`) and refuse any name that doesn't contain `loadtest`.
  - Before deploying, refuse if `docker compose -p "$name" ps -aq` shows existing containers. This also keeps `down -v` from touching a project it didn't create.
  - Add `unset MAILER_HOST` (or `export MAILER_HOST=mailpit`) right after the guard.

### Verdict

**APPROVED.** MAJOR-1 and m1–m9 are resolved. n1 is a MINOR hardening item and can go with the WS-D fixes or integration.
