# Production Go-Live Checklist (Platform-Neutral VM)

Complete every item before serving external production traffic. Items marked **(operator action)** require real infrastructure/accounts outside local verification.

## 1. Secrets & Environment (`deploy/.env.prod`)
- [ ] Copied `deploy/.env.prod.example` to `deploy/.env.prod` (`chmod 600`), never committed.
- [ ] Generated unique strong random values for `POSTGRES_PASSWORD`, `APP_OWNER_PASSWORD`, `APP_RUNTIME_PASSWORD`, `APP_QUEUE_PASSWORD` (alphanumeric/hex only, no CRLF).
- [ ] Generated distinct 64-byte base64 `JWT_SECRET` (strip `\r`) and >= 32-byte random `UNSUBSCRIBE_TOKEN_SECRET`.
- [ ] Set `ALLOW_INSECURE_LOCAL_TRANSPORT=false` (or unset) and confirmed `DB_SSLMODE=require` (or `verify-full`).
- [ ] Set `HOST`, `FRONTEND_URL`, and `FRONTEND_ORIGIN` to the exact production `https://` origin.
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
