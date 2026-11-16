# Production Go-Live Checklist (Platform-Neutral VM)

Complete every item before serving external production traffic. Items marked **(operator action)** require real infrastructure/accounts outside local verification.

## 1. Secrets & Environment (`deploy/.env.prod`)
- [ ] Copied `deploy/.env.prod.example` to `deploy/.env.prod` (`chmod 600`), never committed.
- [ ] Generated unique strong random values for `POSTGRES_PASSWORD`, `APP_OWNER_PASSWORD`, `APP_RUNTIME_PASSWORD`, `APP_QUEUE_PASSWORD` (alphanumeric/hex only, no CRLF).
- [ ] Generated distinct 64-byte base64 `JWT_SECRET` (strip `\r`) and >= 32-byte random `UNSUBSCRIBE_TOKEN_SECRET`.
- [ ] Set `ALLOW_INSECURE_LOCAL_TRANSPORT=false` (or unset) and confirmed `DB_SSLMODE=require` (or `verify-full`).
- [ ] Set `HOST` and `FRONTEND_URL` to the exact production `https://` origin. API CORS is disabled in production (`config/production.yaml`, ADR-024); `FRONTEND_ORIGIN` is obsolete (if your compose template still carries a legacy `FRONTEND_ORIGIN` parameter, either remove it from the template or ensure no service relies on API CORS).
- [ ] Configured private S3-compatible object storage variables: `STORAGE_PROVIDER` (`s3` for external AWS S3/R2, or `minio` for bundled `--profile minio` service), `STORAGE_BUCKET`, `STORAGE_REGION`, `STORAGE_ENDPOINT` (`https://` URL or empty for standard AWS S3), `STORAGE_ACCESS_KEY_ID`, `STORAGE_SECRET_ACCESS_KEY`, and `STORAGE_PUBLIC_ORIGIN` (exact `https://` origin with **no path**, enforced by `src/settings.rs::enforce_production`).
- [ ] Confirmed `QUEUE_URL` points to `app_queue` (never `app_owner`, avoiding a split queue in `public`).

## 2. Database & Roles
- [ ] Managed Postgres provisioned in Multi-AZ (cost decision, Q8) with automated snapshots + PITR (>= 14 days retention) **(operator action)**. `backup.sh`/`restore.sh` only drive the Compose `postgres` service; with managed Postgres rely on provider snapshots/PITR (`db-restore.md`).
- [ ] Executed `deploy/postgres/roles.sql` once as DB superuser/master role; verified `app_runtime` has DML only, `app_queue` owns `loco_queue`, and `app_owner` owns the DB with `USAGE`/`SELECT` on `loco_queue` and `search_path = public, loco_queue`.
- [ ] Existing database from before review-a m11: ran the one-time grant upgrade in `docs/runbooks/db-restore.md` section 4 (`roles.sql` only runs at initdb).
- [ ] `QUEUE_MAX_CONNECTIONS` sized (`API_QUEUE_MAX_CONNECTIONS=2`, `worker` 5) within DB connection budget.

## 3. Email Delivery (SES / SMTP)
- [ ] Domain verified with **SPF**, **DKIM**, and **DMARC** DNS records matching `MAIL_FROM` / `MAIL_DOMAIN` **(operator action)**.
- [ ] Amazon SES moved out of sandbox in the target region; confirmed daily/per-second quota (Q16) and set `max_sends_per_second` in `config/production.yaml` / env accordingly **(operator action)**.
- [ ] `MAILER_HOST`, `MAILER_PORT=587` (or `465`), `MAILER_TLS=starttls` (or `implicit`), and SMTP credentials configured; confirmed `MAILER_TLS` is NOT `none`.
- [ ] Verified RFC 8058 `List-Unsubscribe` / `List-Unsubscribe-Post` headers arrive on notification emails and single-click unsubscribe works end to end (Q15) **(operator action)**.

## 4. TLS, Reverse Proxy & Client IP
- [ ] Mounted valid TLS certificate and private key (`tls.crt` / `tls.key`) into `proxy` (`/etc/nginx/certs`) or enabled ACME/Let's Encrypt renewal **(operator action)**.
- [ ] If deploying behind a cloud LB/CDN, configured `set_real_ip_from <LB CIDR>; real_ip_header X-Forwarded-For; real_ip_recursive on;` in `deploy/nginx/nginx.conf.template`, set `PROXY_HEALTH_ALLOW_CIDR` to the LB/VPC CIDR, and verified `$remote_addr` + `/api/` & `/auth/` 429 rate limits against two distinct client IPs **(operator action)**.
- [ ] Verified `/_readiness` returns `200` from internal LB/health-checker and `403` from public internet IPs.
- [ ] Verified nginx sees real client addresses: from an external host, `/_ping` returns `403` and two different client IPs get separate 429 buckets. If Docker's `docker-proxy` handles the published ports (e.g. `"iptables": false`, or IPv6 without `ip6tables`), every client appears as the bridge gateway inside `PROXY_HEALTH_ALLOW_CIDR`; fix the daemon config or front the VM with an L7 LB plus `set_real_ip_from` first. Set `"userland-proxy": false` in `/etc/docker/daemon.json` (with iptables and ip6tables on), and keep the ports bound on IPv4 (the compose file has no `[::]` bind); re-run the `/_ping` check over IPv4 and IPv6 after any change. `PROXY_HEALTH_ALLOW_CIDR` stays unset (loopback only) unless a load balancer needs the health endpoints **(operator action)**.
- [ ] Verified nginx access & error logs emit no query-string tokens, cookies, or unmasked PII (`limit_req_log_level info`, custom log format).

## 5. Backups, Monitoring & Alerting
- [ ] Scheduled daily cron / systemd timer running `deploy/backup.sh` + off-host encrypted upload **(operator action)**.
- [ ] Completed restore drill (`deploy/restore.sh`) in target environment and recorded RTO/RPO.
- [ ] Scheduled periodic `ops_report` task / `deploy/monitoring/queries.sql` collection with alerts wired to on-call for threshold breaches (10.10, 19.3) **(operator action)**.
- [ ] Log aggregation parses stdout JSON from `api`, `worker`, and `proxy`; confirmed no plaintext secrets or emails appear in logs. The pipeline must tolerate non-JSON lines: Loco prints a plain `press ctrl-c again to force quit` from its own signal handler when `worker` stops (framework output, one line per release).
- [ ] Log-based alerts wired (design 10.10, not covered by `ops_report` or `queries.sql`) **(operator action)**: `outbox_lease_lost`, `email_lease_lost_before_send` / `email_lease_lost_after_send` (> 0: lease too short or worker hung), `email_outcome_unknown_resend` (rising: slow SMTP or worker restarts), `outcome = deferred` per minute (sustained: quota low versus load), and `AuthEmailWorker outcome = stale_or_ineligible` (observe only).
- [ ] `queries.sql` query 7 (19.3 fan-out completeness) is informational: review non-empty results, do not page on them.

## 6. Final Pre-Traffic Smoke
- [ ] (Optional, before any real data exists) Ran `deploy/loadtest/run.sh --env-file <copy of .env.prod with MAILER_HOST=mailpit>` on the target VM with the real stack stopped, and recorded the numbers next to `docs/load-test-report.md`. The script uses its own Compose project and volume, refuses a non-Mailpit mailer, and tears itself down; never point it at the production database.
- [ ] Ran `deploy/release.sh --env-file deploy/.env.prod --base-url https://<your-domain>` (`doctor`, migrations, `worker`, `api`, `smoke.sh` clean).
- [ ] Ran `api task create_admin ...` for initial admin bootstrap (out of band, CLI only), then ran `api task ops_report` -> `healthy: true`.

## 7. Object Storage (S3 / MinIO), Bucket CORS & Slide Lifecycle
- [ ] **Private Bucket ACLs & Block Public Access** **(operator action)**: Confirmed `STORAGE_BUCKET` disables all public-read / public-write ACLs and bucket policies; objects under `submission-files/` are accessible solely via short-lived SigV4 presigned URLs (`upload_url_ttl_seconds = 600`, `download_url_ttl_seconds = 300`).
- [ ] **Bucket Versioning / Replication (Design 14.7)** **(operator action)**: Enabled S3 bucket versioning (or daily replication) with retention `>=` database backup/PITR retention (>= 14 days).
- [ ] **Isolated Storage Origin & CSP `connect-src` (`ADR-021, ADR-024`)**: Confirmed `STORAGE_PUBLIC_ORIGIN` is an `https://` origin distinct from `FRONTEND_URL` (no path component; inline presigned GET opens outside the SPA origin so `sessionStorage` tokens are isolated) and verified the live HTTP `Content-Security-Policy` header contains `connect-src 'self' <STORAGE_PUBLIC_ORIGIN>` without bare `https:`.
- [ ] **Bucket CORS Policy** **(operator action)**: Configured bucket CORS so **only** the exact `FRONTEND_URL` `https://` origin (no `*` wildcard) is permitted for direct browser `PUT` uploads (`AllowedMethods: ["PUT"]` — plus `GET`/`HEAD` if needed, `AllowedHeaders: ["Content-Type"]`, `MaxAgeSeconds` bounded), and verified browser preflight `OPTIONS` succeeds against `STORAGE_PUBLIC_ORIGIN`.
- [ ] **Least-Privilege Storage IAM & V19 (`missing_object_reported_as_not_found`)** **(operator action)**: Granted the app IAM identity `s3:PutObject`, `s3:GetObject`, `s3:DeleteObject` scoped to `arn:aws:s3:::<bucket>/submission-files/*` plus bucket-level `s3:ListBucket` (Option A, design 11.18.5) so `Storage::stat` returns `NotFound` (`404`) on missing objects when `settings.submission_files.missing_object_reported_as_not_found: true` in `config/production.yaml`. (If `s3:ListBucket` is withheld per Option B, set `missing_object_reported_as_not_found: false` and document the 403 ambiguity.)
- [ ] **Storage Probe & Cleanup Scheduler Verification**: Ran `api task submission_file_cleanup` (`--profile tools`) and confirmed `probe: Ok` (no `storage_probe_failed` or `storage_probe_unavailable`), verified `submission_file_cleanup` runs every 10 minutes on `worker`, and wired log/DB alerts for `storage_probe_failed`, HTTP `503` `StoragePermissionDenied` spikes, and `deploy/monitoring/queries.sql` Query 8 (`speaker_submission_files`).

## 8. v1.4 Approval-Based Attendee Registration Cutover (`V54`–`V60`)
- [ ] **Stop-then-Migrate Cutover (`V54`, `V56`)**: Executed `deploy/release.sh --maintenance` so `api` and `worker` stopped cleanly and `pg_stat_activity` drained before applying `m20261401_000001_attendee_applications` (and `m20261402_000001_attendee_notification_types`, `V58`); confirmed zero v1.3 binaries remain running after migration.
- [ ] **Hardened Grants (`TC-MIG-12`)**: Verified `deploy/postgres/harden.sql` ran via `db-grants` and `has_table_privilege('app_runtime', 'attendee_applications', 'DELETE') = false`.
- [ ] **Smoke & Reconciliation (`V56`, `V60`)**: Verified `deploy/smoke.sh` (with `SMOKE_CHECK_REGISTRATION_EVENT_ID` on staging/local) receives `201` with `status: "pending"` and `registered_at: null`, and ran `deploy/monitoring/queries.sql` Queries 9–11 + `task check_registration_counters` + `task ops_report` confirming `0` post-cutover anomalies.
- [ ] **Contention & Queue Index Verification (`V55`, `V57`)**: Re-verified multi-admin approval contention (`contended_attendee_approval.js`, `p95 < 500 ms`, `0`×`5xx`) and `EXPLAIN (ANALYZE)` query plans on `ix_event_participations_pending_queue` when running `deploy/loadtest/run.sh` on staging/target VM.
