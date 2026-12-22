# Runbook: Community Leaderboard Rollout

Turns on the public community leaderboard (ADR-056) on an environment that already runs a release with the contribution system. The ledger, the hooks and the admin tools work from the moment the release is deployed; only the public pages wait for this runbook. Business rules: `docs/improvements/community-leaderboard/business-spec.md`. Technical detail: `docs/improvements/community-leaderboard/technical-reference.md`.

In production the "Community leaderboard" switch starts **off** (`COMMUNITY_LEADERBOARD_ENABLED` defaults to `false` in `config/production.yaml` and `deploy/docker-compose.prod.yml`). The variable only sets the switch's first value; after the first boot the row in `system_feature_flags` decides, and the switch on `/admin/settings` changes it. The "Ink theme" switch on the same page is not part of this rollout.

Run the CLI steps as one-off `api` containers with the production environment, as `docs/runbooks/db-restore.md` does. In this runbook, `event_platform-cli task <name> <args>` stands for:

```sh
docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod run --rm --no-deps api task <name> <args>
```

## 1. Storage policy for evidence files

Evidence files live under the `contribution-evidence/` prefix, and the application's storage credentials are scoped per prefix. Do this before the first evidence upload, or uploads answer 503.

- **Bundled MinIO:** the `minio-init` service in `deploy/docker-compose.prod.yml` already lists `contribution-evidence/*`. Re-run it once on existing deployments: `docker compose -f deploy/docker-compose.prod.yml --env-file deploy/.env.prod --profile minio run --rm minio-init`.
- **AWS S3 or another provider:** add `arn:aws:s3:::<bucket>/contribution-evidence/*` to the application's IAM statement (`docs/runbooks/go-live-checklist.md`, storage section).
- Backups and restores: `docs/runbooks/db-restore.md` lists `contribution-evidence/` with the other prefixes and under its quarantine rule. The daily inventory sweep never deletes an object without a row; it logs it as `quarantined for restore reconciliation`.

## 2. Grant contribution capabilities

No admin has access by default and no screen grants it. An operator grants each capability to a named admin, with a reason:

```sh
event_platform-cli task contribution_access action:grant email:<admin e-mail> capability:contributions.configure reason:"Leaderboard rollout owner"
event_platform-cli task contribution_access action:grant email:<admin e-mail> capability:contributions.manage reason:"Contribution operations"
event_platform-cli task contribution_access action:list
```

- `contributions.view`: read the ledger, internal reasons, evidence and runs.
- `contributions.manage`: view, plus every point operation and evidence upload.
- `contributions.configure`: view, plus scoring rules, re-score and the leaderboard switch.

A grant works only for an active global admin with a verified e-mail (and MFA when `require_mfa_for_admins` is on). Revoke with `action:revoke` and the same arguments. Changing the admin's role to `user` revokes every grant.

## 3. Backfill: dry run, apply, report

1. **Dry run** (the default; writes only a run row with its statistics):

   ```sh
   event_platform-cli task contributions_backfill
   ```

   Read the per-kind table (`would_award`, `would_reverse`, `already_correct`) and the `skipped` reasons. Stop and investigate if the numbers don't match the events and activity you expect.
2. **Apply:**

   ```sh
   event_platform-cli task contributions_backfill dry_run:false
   ```

   It works in batches of 50 events and stores its cursor with each batch. If it stops (deploy, crash, `max_batches:N`), run the same command again: it resumes from the newest `interrupted` or `failed` run; a run whose heartbeat is older than 10 minutes counts as interrupted. Running it again after a completed run writes 0 rows.
3. **Full consistency report** (changes nothing):

   ```sh
   event_platform-cli task contributions_reconcile mode:report scope:all
   ```

   Every counter under `drift` must be 0: `queue_backlog`, `missing_award`, `stale_award`, `orphaned_award`, `points_mismatch`, `invariant_violations`. If one isn't, run `event_platform-cli task contributions_reconcile mode:repair scope:all`, then the report again. `points_mismatch` is reported and never repaired automatically: it means a rule changed under existing rows; decide with the configure holder whether a re-score is wanted.

## 4. Turn the switch on

1. Sign in as an admin who holds `contributions.configure` and open `/admin/settings`, section "Feature switches".
2. Turn on "Community leaderboard" and confirm your identity when asked. Each change in either direction needs a fresh identity check.
3. The rollout guard refuses the change (`409 leaderboard_rollout_incomplete`) until a completed backfill `apply` run exists **and** a later `mode:report scope:all` run with every drift counter at 0. The page lists the missing steps: run them (section 3) and try again.
4. The change applies on the next request, with no redeploy or restart; other processes pick it up within 30 seconds. Pages already open show it on their next full load. The change is written to the admin audit log (`policy.feature_switch_updated`).
5. Check: `/leaderboard` loads for a guest, the "Leaderboard" link shows in the top navigation, and `GET /api/v1/community/contributions/config` answers `leaderboard_enabled: true`.

**Rollback:** turn the same switch off. The public board and contribution pages answer 404 at once; the ledger and the admin tools keep working, and the members' opt-in choices are kept.

## 5. Monitoring

- **Repair queue:** `contributions_reconcile mode:repair scope:recent` runs every 30 minutes from the scheduler. A failed hook never blocks its source action; it leaves a marker in `contribution_reconcile_queue`, which the next run drains. Watch the queue on `/admin/contributions` (tab "Runs & queue") or with:

  ```sql
  SELECT hook, count(*), min(enqueued_at) FROM contribution_reconcile_queue GROUP BY hook;
  ```

  Markers older than one hour mean the repair task is failing: check its logs (`contributions_reconcile`).
- **Errors to watch in logs:** `error` lines from the contribution hooks (each one leaves a queue marker), `warn` from the notice watcher (`ContributionNoticeWatcher`, one per failure streak), and the boot warning that `COMMUNITY_LEADERBOARD_ENABLED` or `INK_THEME_ENABLED` differs from the stored switch (informational; the stored switch wins).
- **Negative balances:** members whose total went below zero after a system reversal show on `/admin/contributions` (tab "Negative balances"). They are off the boards until the total is positive again.
- **Evidence storage:** `contribution_evidence_cleanup` runs every 30 minutes (pending uploads older than 60 minutes) and `contribution_evidence_cleanup mode:inventory` daily at 03:50. A growing number of `quarantined for restore reconciliation` lines means objects exist without rows; compare them with the latest restore before deleting anything by hand.
- **Periodic check:** run `contributions_reconcile mode:report scope:all` after restores and after any manual database change; every drift counter must be 0.
