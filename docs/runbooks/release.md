# Runbook: Release & Rollback

Matches design section 14.6 and section 16.3.3.

- **Backward-compatible (additive) schema changes** can run online using the **expand -> migrate -> contract** pattern via `deploy/release.sh` while existing `api` and `worker` containers drain cleanly during rolling recreation.
- **Non-backward-compatible / cutover transitions (`m20261301..m20261303`, `m20261305`, `m20261401_000001_attendee_applications`, or any schema contraction)** MUST use **Stop-then-Migrate (`--maintenance`)**. `deploy/release.sh` fails closed if any of these migrations are pending on an initialized database without `--maintenance` (`TC-MIG-09`, `V56`: prevents a v1.3 binary from writing unapproved `'registered'` rows after `m20261401` applies).

---

## 1. Standard Zero-Downtime Release (`deploy/release.sh`)

Use for application deploys and strictly additive migrations (for example, adding a nullable column or additive index such as `m20261306_000001_add_participation_user_event_index`):

```bash
./deploy/release.sh --env-file deploy/.env.prod.local --s3
# Or local/MinIO staging:
./deploy/release.sh --env-file deploy/.env.prod.local --local --minio
```

`deploy/release.sh` executes:
1. Build `event-platform:$sha` image and infra images (`postgres`, `proxy`).
2. Start backing services (`postgres`, optional `mailpit`, optional `minio`), generate proxy certs, and inspect DB migration state.
3. Verify `db migrate` safety (aborts if non-backward-compatible migrations are pending without `--maintenance`).
4. Run `migrate` as `app_owner`, bootstrap `loco_queue.pg_loco_queue` if cold DB, and run `db-grants` (`deploy/postgres/harden.sql`).
5. Run `doctor --environment production`.
6. Force-recreate `worker` (1 replica), then `api` (wait `/_readiness`), then `proxy`, and run `deploy/smoke.sh`.

---

## 2. Maintenance / Stop-then-Migrate Release (`--maintenance`)

Mandatory whenever applying `M1..M5` cutover steps, `m20261401_000001_attendee_applications` (v1.4 approval-based attendee registration, `V54`/`V56`), or any destructive/renaming migration. Note: `m20261305_000001_contract_legacy_speaker` still triggers the M5 manifest gate when `events` is present and M5 has not yet run; once on v1.3, upgrading to v1.4 skips `m5_gate` and still enforces `--maintenance` for `m20261401` (`deploy/rehearsals/test_m5_gate_and_release.sh`).

### 2.1 Pre-Release M5 Manifest & Legacy Archive (`deploy/m5_gate.sh`)

> **Q50 / V50 Non-Destructive Policy:** `m20261305_000001_contract_legacy_speaker` stays non-destructive (precheck only). Do **not** drop `events.speaker_id`, `speaker_applications`, or `speaker_profiles` unless Product/Ops formally sign off under **Q39** and a dedicated future contraction migration passes all M5 gates.

When `public.events` exists and `m20261305_000001_contract_legacy_speaker` has not yet been applied (or whenever `--m5-gate always` / `--m5-dir DIR` is passed), `deploy/release.sh` fails closed before `db migrate` unless M5 artifacts pass `deploy/m5_gate.sh verify`.

#### Path B (DB with existing v1.2/v1.3 rows):
1. Export immutable manifest (`id, pid, speaker_id` ordered by `id`, explicitly excluding mutable `events.status`) and legacy snapshots (`speaker_applications`, `speaker_profiles` `pg_dump` + CSVs + checksums):
   ```bash
   ./deploy/m5_gate.sh export --m5-dir deploy/artifacts/m5 --env-file deploy/.env.prod.local
   ```
2. Archive `deploy/artifacts/m5/` permanently as release artifacts (`speaker_id_manifest.csv`, `speaker_id_manifest.meta`, `legacy_speaker_tables.dump`, `.sha256`, `speaker_applications.csv`, `speaker_profiles.csv`, `legacy_tables.meta`).
3. Create `deploy/artifacts/m5/dispositions.csv` with header `event_id,disposition` covering **every** `id` in `speaker_id_manifest.csv` (exact 1-to-1 bijection, no extra or missing IDs). Allowed closed-set values only:
   - `backfilled`
   - `attendee_kept`
   - `draft_published`
   - `draft_deleted`
   - `not_assigned`
4. Verify locally (optional pre-flight before maintenance window):
   ```bash
   ./deploy/m5_gate.sh verify --m5-dir deploy/artifacts/m5 --env-file deploy/.env.prod.local
   ```

#### Path A (Explicit Clean DB — zero rows only):
Only when `events WHERE speaker_id IS NOT NULL`, `speaker_applications`, and `speaker_profiles` all have `0` rows:
```bash
./deploy/m5_gate.sh mark-clean-db --m5-dir deploy/artifacts/m5 --env-file deploy/.env.prod.local
```
`m5_gate.sh verify` rejects `option_a_clean_db.meta` immediately if the live database has any non-zero legacy row.

### 2.2 Execute Maintenance Window

```bash
./deploy/release.sh --maintenance --m5-dir deploy/artifacts/m5 --backup-dir deploy/backups --env-file deploy/.env.prod.local --s3
```

In `--maintenance` mode, `deploy/release.sh` enforces this strict fail-closed sequence:
1. **Build new images** (`event-platform:$sha`, `postgres`, `proxy`) before taking traffic down.
2. **Stop `api` and `worker` (including scheduler)** cleanly (`docker compose stop -t 45 api worker`), verify zero running `api`/`worker` containers remain.
3. **Verify connection drain via `pg_stat_activity`**: query live sessions in `current_database()` for `usename IN ('app_runtime', 'app_queue')` and fail closed if any connection remains after drain wait (`RELEASE_DRAIN_WAIT_SECS`, default `5s`).
4. **Take verified pre-migration `pg_dump` backup** (when `public.events` exists): creates `deploy/backups/pre-migrate-<UTC>-<sha>.dump` (`-Fc --no-owner --no-acl` as `app_owner`), validates non-empty `pg_restore -l` TOC contains `TABLE public events`, and writes `.sha256`.
5. **Run M5 Gate (`deploy/m5_gate.sh verify`)** immediately before `db migrate` (checks live DB `count(*)` + `md5(id:pid:speaker_id ORDER BY id)` against manifest, CSV integrity, closed-set dispositions, and legacy `pg_dump`/CSV checksums; ignores mutable `events.status` changes).
6. **Run `migrate` as `app_owner`** and apply **`db-grants`** (`deploy/postgres/harden.sql`).
7. **Run `doctor --environment production`**.
8. **Start `worker` (1 replica), then `api` (wait `/_readiness`), then `proxy`**, and run **`deploy/smoke.sh`**.

### 2.3 Staged Notification Migration Ordering (`m20261402`, V58)
For `m20261402_000001_attendee_notification_types` (which expands `ck_outbox_events_type` and `ck_email_notifications_type` for `attendee_application.received` and `attendee_application.reviewed`):
- In standard `--maintenance` v1.4 cutover, `m20261401` and `m20261402` run before `worker` starts, so only the new binary handles the new event types.
- If rolling out `m20261402` independently in an incremental deployment (`10.15`), always deploy workers that understand `attendee_application.*` **before** activating outbox inserts on `api`. If an older worker ever claims an unknown `event_type`, it fails that row cleanly with `last_error = 'unknown_event_type'` without losing data; upgrade `worker` and re-arm any such row per [`docs/runbooks/stuck-outbox.md`](./stuck-outbox.md).

---

## 3. Rollback Procedure

SeaORM migrations in this application are **forward-only**. Never run `db down` in production after M1–M3 (`event_participations`, backfill, role normalization + `token_version` increment) or v1.4 (`m20261401` / `m20261402`).

### 3.1 Code-Only Rollback (No Incompatible Schema Change)
1. Identify the previous working `event-platform:<prev_sha>` image tag.
2. Check out the matching commit or override the image tag, then recreate `worker`, `api`, and `proxy`:
   ```bash
   docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod.local up -d --no-deps --force-recreate worker api proxy
   ./deploy/smoke.sh "<BASE_URL>"
   ```

### 3.2 Failed Maintenance Migration / Schema Rollback
1. Keep `api` and `worker` stopped (`docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod.local stop api worker`).
2. Restore the pre-migration `.dump` created in step 2.2(4) (verify `.sha256` first!) following [`docs/runbooks/db-restore.md`](./db-restore.md) (`deploy/restore.sh`).
3. Re-deploy the previous application image, run `db-grants` and `doctor --environment production`, start `worker` + `api` + `proxy`, and verify `deploy/smoke.sh` plus `deploy/monitoring/queries.sql`.
