# Review: Phase 6 WS-B (commit `83029f2`)

Reviewer: Opus (fresh context, read-only on source). Date: 2026-11-14.
Scope: PLAN.md P6-P8 and the WS-B section, the three review-a m11 items deferred to WS-B (PROGRESS.md §3); design 3.9, 10.10, 11.13, 11.15, 12.5, 14.7, 19.3. Uncommitted WS-C files (`deploy/loadtest/`, `docs/load-test-report.md`, working-tree edits under `src/`) are out of scope.

## Verdict: CHANGES_REQUESTED

Most of WS-B is solid. Secrets stay out of git. The m11 grants are read-only and keep `app_runtime` isolated. `restore.sh` really restores into a separate database, with the right owners, ACLs, per-database `search_path` and hardening. The println-to-tracing change loses nothing operators relied on. The baseline restore drill reproduced in 13 s. Two MAJOR findings block approval. Both came from probing the drill with data shaped like real production instead of a near-empty database:

1. **`restore.sh` treats operational-health signals as restore failures.** A correct restore of a normal production dump exits 1 with `restore FAILED`. With an in-flight outbox lease, it aborts before the post-restore sweeps that design 12.5 prescribes. Reproduced twice.
2. **`queue_failed > 0` is not the 10.10 threshold ("abnormal increase").** With Loco's `failed_days: 30` retention, one ordinary failed auth-email job keeps `ops_report` red for 30 days. The runbook has no way to clear it.

Both have small, concrete fixes.

## Evidence (what I ran)

| Check | Result |
|---|---|
| `git show 83029f2 --stat` | 24 files. No env file, key, cert or dump. The diff has 0 PEM headers and 0 `PGDMP` magic. Emails in the diff are only the commit author/trailer and `@example.com` / `@example.test` test fixtures. |
| Secret values from `deploy/.env.prod.local` (all `*PASSWORD`, `*SECRET`, length 48-88) | `git grep -F` against `83029f2`: 0 files. In the diff: 0 hits. Other matches were only non-secrets (DB name, localhost URLs, an `example.com` sender, and the 5-char Mailpit dummy password, which is a common word). `deploy/.env.prod*` and `deploy/backups/` are git-ignored (`.gitignore:22,36`). |
| Postgres image contents | `/opt/harden.sql` and `/opt/roles.sql` in `event-platform-postgres:1` are byte-identical to the commit. |
| `IMAGE_TAG=83029f2 docker compose --profile local ... up -d` (clean volume) | All healthy in 14 s. `migrate` and `db-grants` exited 0. |
| `SMOKE_MAILPIT_URL=... deploy/smoke.sh https://localhost:8443` | 6/6 ok, `SMOKE PASSED`. |
| m11 grants on the primary | `pg_db_role_setting`: `app_queue` `search_path=loco_queue`, `app_owner` `search_path=public, loco_queue`. `app_owner` has USAGE on `loco_queue` and SELECT on `pg_loco_queue`, but no INSERT and no CREATE. `app_runtime` has no USAGE on `loco_queue`. |
| `deploy/backup.sh --env-file deploy/.env.prod.local` | `backup OK` (46,427 bytes, 2 s), exit 0. File mode `-rw-r--r--` (see m2). |
| `deploy/restore.sh <dump> --env-file ...` (baseline) | 19.3 = `0\|0\|0\|0`. All 4 tasks ran with JSON output. `ops_report` `healthy:true`. `RESTORE DRILL PASSED ... in 13s`, exit 0. |
| Restored DB privileges | `public` tables are owned by `app_owner`, `loco_queue` by `app_queue`. `app_runtime`: DELETE on `users` f, DELETE on `events` t, INSERT on `seaql_migrations` f, USAGE on `loco_queue` f, CREATE on `public` f. `app_owner` SELECT on `pg_loco_queue` t. Database owner `app_owner`. `datacl` is identical to the primary. Both per-database `search_path` rows are present for `event_platform_restore`. |
| **Probe A:** worker stopped; one `outbox_events` row with `status='processing'` and `lease_expires_at = now() - 15 min` (a dump taken mid-fan-out, restored later); backup; restore | `19.3 invariant counts ... = 0\|0\|0\|1`, `restore FAILED`, **exit 1**. No sweep ran. Running `outbox_sweep` by hand on the restored DB gave `marked:1`, but the row stayed `processing` with an expired lease: the reclaim happens in a worker, and none runs against the drill DB. (MAJOR-1) |
| **Probe B:** one `pg_loco_queue` row `status='failed'`, 2 days old (inside `failed_days: 30`); backup; restore | 19.3 `0\|0\|0\|0`, then `ops_report` printed `{"healthy":false,"breaches":["queue_failed_gt_0"],...}` and `Error: Message("ops_report threshold breach: queue_failed_gt_0")`. `restore.sh` **exit 1**, although the restore was correct. `ops_report` on the primary: exit 1. (MAJOR-1, MAJOR-2) |
| `ops_report` JSON | Only counts and threshold names: no IDs, emails or tokens. |
| Truncated dump (first 30 KB) | `pg_restore: error: could not read from input file`, exit 1 at the TOC check. The target DB was untouched. |
| `--target-db event_platform` without the flag; `--target-db 'x;drop'` | `refusing to drop and recreate primary ...` exit 2; `invalid target database identifier` exit 2. |
| Runbook command `exec -T postgres psql -U app_owner -d event_platform < deploy/monitoring/queries.sql` | Works (socket trust inside the container), exit 0. |
| `queries.sql` query 3 with one `pg_loco_queue` row in `processing` | `queue_working` = 0, real `processing` = 1. Loco 1.3.1 `JobStatus` serialises as `processing`, not `working` (m3). |
| Runbook command `docker compose ... logs --tail=... worker \| jq .` | `jq: parse error: Invalid numeric literal at line 1, column 9`, caused by the `worker-1 \|` prefix. With `--no-log-prefix` it parses (m4). |
| JSON logs after smoke and about 1 min of scheduler ticks | api 59 lines, 0 non-JSON. worker 36 lines, 1 non-JSON: `press ctrl-c again to force quit`, printed by Loco's own signal handler when I stopped the worker (m10). 0 raw email addresses in either. 10 `... sweep finished` JSON events. |
| Teardown | `docker compose --profile local ... down -v`: containers, network and `event-platform-prod_pgdata` removed. My 3 dumps under `deploy/backups/` and the scratch truncated dump were deleted. The dev stack (`web-source-postgres-1`, `web-source-mailpit-1`) was untouched throughout. |
| Not run (by instruction) | `cargo fmt/clippy/test`; the orchestrator runs the gate. |

## Findings

### MAJOR

**MAJOR-1: `restore.sh` fails a correct restore on operational-health signals, and on in-flight leases it never reaches the 12.5 sweeps.**
`deploy/restore.sh:169-194` (invariant gate) and `:199-205` (`ops_report` without `allow_degraded`).

Design 12.5 says that after a restore, leases in the restored data "expire naturally" and the sweeps are run. Design 3.9 says the drill is "restore to a separate environment and run the smoke test". The script turns four health signals into hard failures. A real production dump will routinely show them, and the drill DB cannot clear them, because no worker runs against it (and none should, or it would send real email):

- The 19.3 lease query (expired more than 10 min) is non-zero for any row that was `processing` or `sending` at dump time, once the restore happens more than about 15 min later. This is the normal case for any non-fresh dump. The script exits at line 193, before the sweeps. Even after the sweeps the row stays expired (Probe A).
- `ops_report` breaches on `queue_failed > 0` (any failed job in the last 30 days, Probe B), on `queue_backlog_5m` (restored queued or retrying jobs whose `run_at` has passed), and on `email_failed_1h` / `outbox_failed`. Production data plausibly carries any of these.

The result is `restore FAILED`, exit 1, on a good backup. In a quarterly drill that is a false alarm. In a real incident it tells the operator the backup is bad. The local drill passed only because the database was nearly empty.

Fix:
- Keep the hard gate on the three data-integrity invariants: counter drift, published without outbox, speaker without profile. A consistent `pg_dump` snapshot must satisfy them.
- Make the lease query report-only. Print the count, with a note that the leases clear once a worker runs against the restored DB (12.5).
- Run the sweeps before any report.
- Run `ops_report allow_degraded:true` so it prints the JSON but does not fail the drill.
- Document this in `docs/runbooks/db-restore.md` §2: what "PASSED" means, and which breaches are expected on restored data.
- Re-run Probe A and Probe B. Both should end in `RESTORE DRILL PASSED` with the counts shown.

**MAJOR-2: `queue_failed > 0` contradicts the 10.10 threshold and pins `ops_report` red for up to 30 days, with no recovery step.**
`src/tasks/ops_report.rs:62-64`, `deploy/monitoring/queries.sql:30,35`, `docs/runbooks/stuck-outbox.md:60-61`.

Design 10.10 sets the alert for "Job queue `failed`" at "tăng bất thường" (an abnormal increase), not "greater than 0". `config/production.yaml` keeps failed jobs for `failed_days: 30`. `AuthEmailWorker` runs with `max_retries 3` (19.4), so a short SMTP outage produces failed jobs, and that is expected behaviour. One such job makes `ops_report` exit 1 on every run for 30 days (Probe B). Any alert built on it then stays permanently red and hides real breaches. It also feeds MAJOR-1.

The runbook's Case C makes this worse:
- It says a failed row means "the worker panicked or lost Postgres connectivity". That is wrong for `AuthEmailWorker`.
- It gives no way to clear the row, so §3's "confirm `healthy: true`" cannot be reached.

Fix:
- Count only recent failures, for example `status = 'failed' AND updated_at > now() - interval '1 hour'`, and alert above a small N. Keep the all-time count as an informational metric.
- Add a test that a failed job older than the window does not breach.
- In Case C, add `api jobs retry` (Loco 1.3.1 `jobs retry`) or `api jobs purge --status failed ...` after triage, and correct the cause description.

### MINOR

- **m1. Database passwords go onto host command lines.** `deploy/backup.sh:54-57`; `deploy/restore.sh:84-97,128-141,164-167,196-204`. `docker compose exec -e PGPASSWORD="$pw"` and `run -e DATABASE_URL="postgres://app_runtime:<pw>@..."` put the secret in the argv of the `docker compose` process, which any local user can read in `ps` or `/proc/*/cmdline` while it runs (minutes for a large `pg_dump`). Fix: `export PGPASSWORD` (or `DATABASE_URL`, `QUEUE_URL`) in the script and pass `-e PGPASSWORD` with no value; Compose then reads it from the environment. I used that form during Probe A and it works.
- **m2. Dumps are written world-readable.** `deploy/backup.sh:45-48`. The dumps hold all user PII and password hashes. Fix: `umask 077` at the top of the script (the directory then gets `0700` and the files `0600`). Mention it in `db-restore.md` §1 next to "ship off-host encrypted".
- **m3. `queries.sql` counts a Loco job status that does not exist.** `deploy/monitoring/queries.sql:33`. `status = 'working'` is always 0; Loco 1.3.1 uses `processing` (`bgworker/mod.rs` `JobStatus`, verified live). Fix: `'processing'`.
- **m4. Runbook log commands fail as written.** `docs/runbooks/failed-emails.md:18-19` and `docs/runbooks/stuck-outbox.md:10`. `docker compose logs ... | jq` gives a parse error because of the service prefix (verified). Fix: add `--no-log-prefix`.
- **m5. The `failed-emails.md` error-code table and bulk-retry filter use codes the app never writes.** `docs/runbooks/failed-emails.md:24-29,55`.
  - The runbook uses `smtp_auth`, `config`, `throttled`, `connect_error` and `smtp_permanent_5xx`.
  - The notification vocabulary is `timeout`, `smtp_transient`, `outcome_unknown`, `render_error`, `smtp_permanent` and `invalid_address` (`src/services/email_notifications.rs:395-424,549`, design 6.10/10.8).
  - Today the bulk retry only matches `smtp_transient`, and the triage table points at rows that never exist.
  - Fix: rebuild the table and the `IN (...)` list from that vocabulary.
- **m6. The m11 grants reach only new databases, and the `harden.sql` comment is wrong.**
  - `roles.sql` runs once, at initdb. The `harden.sql` DO block is a no-op as `app_owner`, which is how both `db-grants` and `restore.sh:164-167` run it. The comment at `deploy/postgres/harden.sql:11-13` says restore runs it as superuser or `app_queue`, but the grants there actually come from `restore.sh:142-150`.
  - A database initialised before this commit never gets USAGE on `loco_queue` for `app_owner`, so `backup.sh` there would fail with permission denied on `loco_queue`. No production exists yet, so the impact is low.
  - Fix: correct the comment, and add a one-time superuser upgrade snippet (the four lines from `roles.sql:41-46` plus `GRANT SELECT ON ALL TABLES IN SCHEMA loco_queue TO app_owner`) to `db-restore.md` or the go-live checklist.
- **m7. The scripts assume the Compose `postgres` container; the runbooks assume managed Postgres.**
  - `deploy/backup.sh:54-57` and `deploy/restore.sh:84-167` always `compose exec postgres ... -h 127.0.0.1`, while `restore.sh:49-52,196-197` sends the tasks to `DB_HOST`. With a managed DB (`go-live-checklist.md:14`, `db-restore.md:14` "schedule backup.sh daily"), the backup dumps the wrong database and the restore writes to one host but verifies on another.
  - Fix: refuse to run when `DB_HOST` is not `postgres`, and say in `db-restore.md` §1 that managed Postgres relies on provider snapshots and PITR. A weekly `pg_dump` there needs a `pg_dump` against `DB_HOST` (14.7).
- **m8. The drill database is never dropped.** `docs/runbooks/db-restore.md:16-34`. After a drill, `event_platform_restore` remains: a full PII copy that `app_runtime` and `app_queue` can connect to, using double the storage. Fix: a final runbook step `DROP DATABASE event_platform_restore;` (as superuser), or a `--drop-after` flag.
- **m9. `release.md` overstates the INFRA_TAG guarantee.** `docs/runbooks/release.md:21`. `release.sh:57` runs `compose build postgres proxy` on every release. When `deploy/postgres/*` changes, as it does in this very commit, the image changes under the same `INFRA_TAG`, and `up -d --wait postgres` recreates the DB container. Fix: reword it ("a cached no-op unless `deploy/postgres` or `deploy/nginx` changed, in which case Postgres or the proxy restarts; bump `INFRA_TAG` and schedule it"), or make `release.sh` skip infra builds unless asked.
- **m10. Not 100 % JSON on stop.** Loco prints a plain `press ctrl-c again to force quit` on SIGTERM, so the worker emits one non-JSON line at every release. This is framework output and cannot be fixed in the app. Note it in `go-live-checklist.md:34` so the log pipeline tolerates non-JSON lines rather than failing on them.
- **m11. `ops_report` puts its raw SQL in the task, and a missing queue table reads as healthy.**
  - `src/tasks/ops_report.rs:78-213` holds about 130 lines of SQL. The other tasks delegate to `services::*` or models (AGENTS.md: slim entry points). Fix: move the snapshot to `src/services/ops.rs` (or a model) and keep `OpsSnapshot::breaches` with it.
  - `ops_report.rs:94-96` returns `(0,0,0)` when `to_regclass('pg_loco_queue')` is NULL, so a mis-pointed `QUEUE_URL` reports `healthy:true`. Fix: report `queue_table_missing` as a breach in production.
- **m12. The tests prove breach, but "not breached" only on an empty DB.**
  - `tests/requests/ops_report.rs:21-29`. No test shows that a value under a threshold passes: a 5-minute-old pending outbox, or 1 failed out of 100 sent. Those are the cases that catch an off-by-one or a ratio bug.
  - The PII assertion at `:71-74` checks the error string, which never contained an email, and not the printed JSON.
  - Fix: add one below-threshold case per ratio or age threshold, and assert on the serialised `OpsSummary`.
- **m13. Monitoring coverage gaps against 10.10 and 19.3.**
  - The log-based 10.10 alerts appear in neither `queries.sql` nor the go-live alert item (`go-live-checklist.md:33`): `outbox_lease_lost`, `email_lease_lost_*`, `email_outcome_unknown_resend`, `outcome = deferred`, `stale_or_ineligible`.
  - The fifth 19.3 query (fan-out completeness, "reference only") is omitted without a note.
  - Multi-AZ is present but not tagged Q8 (`go-live-checklist.md:14`).
  - Fix: list the log-based alerts as operator actions, add the 19.3 query to `queries.sql` with an "informational" header, and tag Q8.
- **m14. Latent `SIGPIPE` false failure.** `deploy/backup.sh:63`; `deploy/restore.sh:102,133`. Under `set -o pipefail`, `echo "$toc" | grep -q` can return 141 when the TOC exceeds the pipe buffer and `grep -q` exits early. The script then reports a valid dump as failed. Fix: `grep -q 'TABLE public events' <<<"$toc"`.

## Items checked and accepted

- **Separate-database restore.** The default target is `event_platform_restore`. The primary is refused without `--allow-overwrite-primary`, and the target name is validated against an identifier regex and passed with psql `:"var"` quoting. The live database is never touched in the default path. A truncated or corrupt dump fails at the TOC check before any DROP. A failure mid-`pg_restore` (`--exit-on-error`, `set -e`) leaves only the scratch target partly filled, and the next run drops and recreates it.
- **Ownership and privileges after restore.** `--no-owner --no-acl` dumps, `public` restored as `app_owner`, `loco_queue` as `app_queue`. Default privileges are re-declared in the new database before the data is loaded, so `app_runtime` grants appear. `harden.sql` is re-applied, and both per-database `search_path` settings (which `pg_dump` omits) are re-applied. Verified against the primary above.
- **m11 least privilege.** `app_owner` gains read-only access to `loco_queue`: USAGE, SELECT, and sequence USAGE/SELECT, with no write and no CREATE. Job payloads hold internal IDs only (11.13), and `app_owner` already owns all application data, so this widens nothing material. `app_runtime` stays out of `loco_queue`. The `harden.sql` DO block is idempotent. `roles.sql` is run-once by design (`CREATE ROLE`), as before.
- **`QUEUE_URL` caveat.** It is documented in `stuck-outbox.md:17` and `go-live-checklist.md:11` (`app_queue` only; `app_owner` would create a second `public.pg_loco_queue`). PITR is marked as an operator action (`db-restore.md` §3, `go-live-checklist.md:14`). Q15 and Q16 are present and marked as operator actions.
- **`ops_report` behaviour.** Exit 1 on breach (verified through the CLI), exit 0 when healthy, and an `allow_degraded:true` override. The JSON carries counts and threshold names only. The thresholds for outbox age (>600 s), email failure ratio (>5 % of sent), stale pending email, 5-minute leases, queue backlog and the three 19.3 invariants (with the 30-day `published_at` bound from 19.3's note) match the design text, apart from MAJOR-2.
- **println removal.** Every removed line had an equivalent structured event: `outbox_sweep finished` / `email_notification_sweep finished` with `marked` and `enqueue_failures` from the services, `purge_history finished`, `complete_past_events finished`, and per-event `registration counter mismatch` with `event_pid` (a UUID, not PII). `cargo loco task` users see the same counts as log lines. `--no-banner` is correct for both `api` and `worker`.
- **`production_yaml_enforces_json_logging_and_safe_flags`.** It loads the real `config/production.yaml` with fake env values. It asserts JSON format, `pretty_backtrace: false`, no file appender, `database.enable_logging: false`, no auto-migrate, truncate or recreate, an empty `ident`, no queue flush, `check_production_safety` and the transport guard. Env mutation is restored by a guard and the test is `#[serial]`. No other unit test reads process env.
- **Runbooks, other content.** The `release.md` flow matches `release.sh` (`--base-url`, `--local`, cold-start queue bootstrap, `nginx -s reload`). Rollback through `IMAGE_TAG` in the shell (which overrides the env file) is correct. The admin endpoints #43/#44/#45 match `src/controllers/admin_notifications.rs:80-82`. The outbox re-arm SQL uses existing columns and satisfies `ck_outbox_events_lease` / `_terminal`.

## Requested before re-review

Fix MAJOR-1 and MAJOR-2. Then re-run Probe A (an expired in-flight lease in the dump) and Probe B (one failed job less than 30 days old): both should end in `RESTORE DRILL PASSED`, with the lease and queue counts reported but not fatal. m1-m5 are cheap and belong in the same pass. The rest can go into WS-D or integration.

---

## Re-review (800e0ec): APPROVED

Commit `800e0ec` ("phase6 ws-B: review fixes (restore gate, recent queue failures, ops service, runbooks)"). Same rules: read-only on source, no cargo, the gate left to the orchestrator (the worker reports fmt and clippy clean, 119 unit + 459 integration tests passed, 0 failed). I read `git show 800e0ec` against every finding. I built the image from a clean `git archive 800e0ec` (tag `rb-800e0ec`, removed afterwards), so working-tree WS-C edits played no part. `deploy/` in the working tree is identical to the commit (`git diff --quiet 800e0ec -- deploy/...`).

### Evidence (what I ran)

| Check | Result |
|---|---|
| `git archive 800e0ec \| docker build -t event-platform:rb-800e0ec -` | Built (cached, 43 s). |
| `up -d` (`--profile local`, clean volume) + `smoke.sh` with Mailpit | `SMOKE PASSED`. |
| Primary DB with one `failed` job 2 days old, then `api task ops_report` | `healthy:true`, `breaches:[]`, exit 0. The old failure is now informational. |
| **Probe A + B in one dump** (worker stopped; an outbox row `processing` with its lease expired 15 min ago; the 2-day-old failed job), then `backup.sh` and `restore.sh` | Order: `outbox_sweep`, `email_notification_sweep`, then the invariants `0\|0\|0\|1` with two `NOTE` lines (design 12.5), then `check_registration_counters`, then `ops_report (allow_degraded)`, which printed `healthy:false` with `outbox_oldest_unfinished_gt_600s` and `expired_outbox_leases_gt_0` (no queue breach for the old job). Result: `RESTORE DRILL PASSED ... in 14s (integrity invariants 0; expired_leases=1, informational)`, **exit 0**. |
| 4 `failed` jobs 10 min old plus the old one, then `ops_report` on the primary | `breaches:["queue_failed_1h_gt_3"]`, `queue_failed_1h:4`, `queue_failed_total:5`, `Error: ... queue_failed_1h_gt_3`, **exit 1**. |
| Runbook Case C commands, verbatim: `api jobs purge --status failed --max-age 1 --environment production` | exit 0. Only the 2-day-old job was deleted; the 4 recent ones remained. |
| Runbook: `api jobs retry --environment production` | `4 job(s) moved back to the queue`, exit 0. All 4 are now `queued`. |
| `psql -U app_owner < deploy/monitoring/queries.sql` | exit 0. Query 3 shows `queue_processing`, `queue_failed_1h`, `queue_failed_total`. The new query 7 (19.3 fan-out completeness) runs and returns 0 rows. |
| Secrets on argv | `backup.sh` and `restore.sh` at `800e0ec`: no `-e NAME=value` remains. Every password or URL is passed as `NAME=... compose ... -e NAME`. |
| Loco 1.3.1 source | `pg.rs` sets `updated_at = NOW()` when it marks a job failed, so the 1 h window counts what it claims to. `jobs purge` takes `--status/--max-age/--dump`, `jobs retry` takes `--id`, and `--environment` is a global flag. The `lease_expired` code used in the bulk retry exists (`email_notifications.rs:550`). |
| Teardown | `down -v`; dumps, scratch log and the `rb-800e0ec` image deleted; only the dev stack and unrelated containers remain. |

### Per-finding status

| Finding | Status | Notes |
|---|---|---|
| MAJOR-1 restore gate | **Resolved** (reproduced) | `restore.sh:176-225`. The sweeps run first. Only drift, missing outbox and speaker without profile are fatal (an empty or malformed result also fails, via `${x:-x}`). The lease count is a `NOTE`; `ops_report allow_degraded:true` prints and does not gate. `db-restore.md` explains what PASSED means. |
| MAJOR-2 `queue_failed > 0` | **Resolved** (reproduced) | `services/ops.rs:58-60,88-90,143-144`: more than 3 failures within 1 h breaches; `queue_failed_total` is informational. `queries.sql` matches. Case C is rewritten (the AuthEmailWorker cause, plus verified `jobs retry` / `jobs purge`). New tests cover old-not-breaching, 4 recent breaching and 3 recent not breaching. |
| m1 argv secrets | Resolved | env pass-through everywhere. |
| m2 umask | Resolved (code) | `umask 077` at `backup.sh:10`. On NTFS/Git Bash the mode still reads `-rw-r--r--`, as POSIX modes are not enforced there; on a Linux VM it gives 0600. |
| m3 `'working'` | Resolved | `'processing'`. |
| m4 `--no-log-prefix` | Resolved | both runbooks. |
| m5 error codes | Resolved | The table and `IN ('smtp_transient','lease_expired')` now match the app's vocabulary. |
| m6 harden comment / upgrade | Resolved | Corrected comment; one-time grant upgrade in `db-restore.md` §4, linked from the go-live checklist. |
| m7 DB_HOST | Resolved | Both scripts refuse unless `DB_HOST=postgres`; the managed-PG path is documented. |
| m8 drill DB cleanup | Resolved | `db-restore.md` "After the drill" (`DROP DATABASE`). |
| m9 release.md INFRA_TAG | Resolved | Reworded to match `release.sh`. |
| m10 non-JSON shutdown line | Resolved (documented) | go-live checklist §5. |
| m11 SQL in task / silent missing table | Resolved | SQL moved to `src/services/ops.rs`; the task only prints and sets the exit code. `queue_table_missing` is a breach in production only (dev and test without a queue table stay quiet). |
| m12 tests | Resolved | Below-threshold case (5-min outbox, exactly 5 % = 1/20, 3 recent failed jobs), assertions on the serialised `OpsSummary`, and a PII check on the JSON. |
| m13 monitoring gaps | Resolved | Log-based 10.10 alerts listed as an operator action; 19.3 query 7 marked informational; Q8 tagged. |
| m14 SIGPIPE | Resolved | here-strings in both scripts. |

### Remaining observations (non-blocking, no action required for WS-C)

- `tests/requests/ops_report.rs` creates and drops a scratch `pg_loco_queue` in the test database. Tests are `#[serial]`, and Loco recreates the table at the next queue boot, so this is safe today. If a future non-serial test relies on that table, give the scratch table its own schema.
- `ops_report` against restored or old data reports `outbox_oldest_unfinished_gt_600s` for any in-flight row. That is correct and now documented as expected in `db-restore.md`.
