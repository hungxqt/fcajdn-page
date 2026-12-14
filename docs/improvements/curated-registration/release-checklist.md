# Curated Registration: Production Release Checklist

Ordered, manual steps for the production cutover of the curated-registration release. Detailed commands, SQL and the rollback live in `docs/runbooks/release.md` section 4; restore pairing in `docs/runbooks/db-restore.md` section 8. Tick an item only with evidence from the environment being released.

**Status:** no step of this checklist has been executed. Gate 11.B (local rehearsal), 11.C (staging rehearsal) and 11.D (handoff) of `implementation-plan.md` are **pending**. Local success never substitutes for staging.

## Read this first: merging to `main` triggers a deploy attempt

- Merging the integration PR into `main` starts `.github/workflows/deploy.yml` **automatically** (CI no longer runs again on `main`; it runs on the pull request), which builds the image and tries `deploy/release.sh --no-build` on the host **without** `--maintenance`.
- `deploy/release.sh` (and `.github/workflows/deploy.yml`) keeps both `m20261120_123145_curated_registration_phase1` and `m20261122_141653_curated_registration_phase2_contract` in its `pending_non_compat` list. On a database that already has `events`, it fails closed before stopping anything or migrating. The old release keeps serving; only an unused image remains in Docker Hub. So the automatic deploy **cannot** apply the curated migrations.
- The real cutover is therefore **manual**, with `maintenance = true` (Actions -> Deploy -> Run workflow, or `deploy/remote-deploy.sh --maintenance`, or `deploy/release.sh --maintenance` on the host), only after a verified backup.
- Expect one red automatic deploy run after the merge; that is the safety net working, not an incident. Do not "fix" it by removing the ids from `release.sh`.

## Ordered steps

1. [ ] **Announce** the maintenance window (template: `release.md` section 4.5), at least one working day ahead. Tell users that event data is cleared and accounts are kept.
2. [ ] **Pre-flight:** staging rehearsal (11.C) recorded as passed; integration PR merged; image `event-platform:<sha>` available on the host; previous image tag and previous SHA written down for rollback; automatic deploy run after the merge checked (expected: fail-closed).
3. [ ] **Maintenance on:** announce read-only or switch the proxy to maintenance; stop `api` and `worker` (`docker compose ... stop -t 45 api worker`).
4. [ ] **Backup, verify restore, record:** `deploy/backup.sh`, then a `deploy/restore.sh <dump>` drill; write down the dump path and sha256; record `count(*)` of `users` and `admin_audit_logs`; export the object-storage keys (`event_banners.object_key`, `speaker_submission_files.object_key`) to `orphaned-objects.csv` (SQL in `release.md` section 4.3 step 4). **The `event_data_wipe` tracing lines are NOT emitted with the default logger config** (rehearsal finding: 0 matches); they need `RUST_LOG="warn,event_data_wipe=warn,sea_orm_migration=info"` on the migrate command, captured with `tee` (for example `RUST_LOG=... cargo loco db migrate 2>&1 | tee migrate.log; grep event_data_wipe migrate.log > orphaned-objects.log`). The compose `migrate` service does not forward `RUST_LOG`, so run Phase 1 by hand with `-e RUST_LOG=...` first or rely on the SQL export. An empty `orphaned-objects.log` after a wipe with existing banners or files means the capture failed.
5. [ ] **Stop queue and worker confirmed:** no `api`/`worker` containers running; zero `app_runtime`/`app_queue` sessions in `pg_stat_activity` (`release.sh --maintenance` re-checks this and fails closed).
6. [ ] **Set `EVENT_DATA_WIPE_CONFIRM=yes`** (host `deploy/.env.prod` or the shell running the release) for this one release. Phase 1 refuses to wipe a non-empty event domain without it.
7. [ ] **Purge the Loco queue** of `OutboxDispatchWorker` and `SendEmailNotificationWorker` jobs as the `app_queue` role (statement in `release.md` section 4.3 step 6). The migration does not touch `loco_queue.pg_loco_queue`, and `release.sh` starts the worker right after migrating, so this happens before the release command.
8. [ ] **Migrate Phase 1 then Phase 2** with `release.sh --maintenance` (one `db migrate`, ids in order; capture output with `tee`). Phase 1 wipes the event domain (keeps `users`, `admin_audit_logs`) and applies the schema; Phase 2 refuses to run if it finds live legacy rows (`waitlisted` participations, `allocated`/`consumed` extra-slot allocations, `requested` fallbacks) and then drops the legacy tables and columns.
9. [ ] **Remove `EVENT_DATA_WIPE_CONFIRM`** from the environment.
10. [ ] **Post-migration SQL checks** (`release.md` section 4.4): both migrations recorded; event-domain counts zero before traffic; `users`/`admin_audit_logs` counts preserved; `events.venue_capacity_limit` NOT NULL; both per-type active unique indexes present and `uq_event_participations_active` absent; no approved speaker with a live attendee row; `f_hard_delete_event` body free of dropped objects; `deploy/monitoring/queries.sql` Query 6 (counter drift), 9, 16 (`legacy_tables_present = 0`, `legacy_columns_present = 0`) and 18 (`premature_tickets_on_unconfirmed_rows = 0`); `api task check_registration_counters`; `api task ops_report` healthy. **Any miss is a stop condition:** keep traffic off and go to the rollback below.
11. [ ] **Start and smoke test** (`deploy/smoke.sh` plus the list below), then re-enable traffic and announce completion.
12. [ ] **After acceptance only:** remove the orphaned banner and slide objects listed in `orphaned-objects.csv` (or leave them to a bucket lifecycle rule). Keep the backup until the retention period for the release ends.

**Rehearsal note:** `deploy/postgres/harden.sql` needs the roles `app_owner`/`app_runtime`/`app_queue`, so it can only be rehearsed where they exist (a database initialised with `deploy/postgres/roles.sql`).

## Smoke test list (after the cutover)

- [ ] `deploy/smoke.sh` passes; `/_readiness` healthy; scheduler lists the 11 jobs of `config/production.yaml` (including `enqueue_finalize_reminders` and `event_banner_cleanup`, no `reconcile_waitlist`).
- [ ] Existing account can log in (accounts survived the wipe). An account with an incomplete profile gets `409 profile_incomplete` when applying, then completes the applicant profile in account settings (`/settings/notifications#profile-details`; the old `/me/profile` URL redirects there) and applies. The registration modal shows a notice with an 'Update application profile' button instead of redirecting automatically.
- [ ] A new application is `pending` (also on an event at or above its target `N`); the public event JSON (`GET /api/v1/events/{id}`) has `null` `registered_count`/`seats_remaining`, no room limit, `ETag` of the form `"banner-<version>-<hash>"` and `Cache-Control: private, no-cache`.
- [ ] Admin review screen shows the applicant profile and links. Approving beyond the target returns `409 confirmation_required` until `confirm_over_limit` is sent; approval e-mail and ticket link arrive.
- [ ] Reject is silent: the applicant still sees `pending` and no e-mail is sent. `finalize-preview` shows the counts; `finalize` closes attendee **and** speaker intake and sends exactly one rejection e-mail per un-notified rejected application; pressing it again sends nothing new.
- [ ] Manual add of a rejected person: new `registered` row, approval e-mail with QR, no stale rejection e-mail. Revoke of a `registered` attendee frees one seat, promotes nobody, sends the dedicated revoke e-mail.
- [ ] Speaker submit with "also apply as attendee" creates both rows; approving the speaker cancels the attendee row and the old attendee QR is rejected at check-in while the speaker QR is accepted. Speaker rejection e-mail carries the review note.
- [ ] Tracking page (`/admin/participation-tracking`) loads; admin event detail `GET /api/v1/admin/events/{id}` works.
- [ ] Hard-delete of a throwaway published event succeeds and writes an `event.deleted` audit row (drafts write `event.draft_deleted`).
- [ ] Retired routes answer the JSON `404`: `POST /api/v1/events/{id}/waitlist`, `GET /api/v1/admin/waitlist`, `POST /api/v1/admin/events/{id}/capacity`.
- [ ] No deadlocks or lock timeouts in `api` and `worker` logs; `ops_report` healthy.

## Stop conditions (from the plan, task 11.D)

Counter mismatch; approved speaker with an active attendee row; inadmissible ticket accepted at check-in; public counts or room limit leaked; rejected status or `review_note` visible before finalize; deadlocks or lock timeouts. Use forward fixes and a verified restore only. Never run a production down migration (both curated `down` functions refuse to run).

## Rollback

Restore from the verified pre-migration backup together with the **previous** application image (the curated image cannot run on the legacy schema). Steps: `release.md` section 4.6 and `db-restore.md` sections 3 and 8. Keep the orphaned storage objects; the restored rows reference them.

## Rehearsal evidence (to be filled in, not yet run)

| Gate | Environment | Date | Migration ids applied | Commands and results | Result |
|---|---|---|---|---|---|
| 11.B local rehearsal | disposable local database seeded with legacy data on the `origin/main` schema (34 migrations) | 2026-11-22 | `m20261120_123145_curated_registration_phase1`, the three `m20261121_*` migrations, `m20261122_141653_curated_registration_phase2_contract` | Phase 1 refused without `EVENT_DATA_WIPE_CONFIRM` and changed nothing; with it the event domain was wiped and `users`/`admin_audit_logs` kept; Phase 2 refused with a live `waitlisted` row and succeeded after it was removed; dropped objects gone, `f_hard_delete_event` works, queries 16 and 18 return 0; `release.sh` gate test passes. Finding: the `event_data_wipe` log needs `RUST_LOG` (now documented). | pass |
| 11.C staging rehearsal | staging copy | pending | pending | pending | pending |
