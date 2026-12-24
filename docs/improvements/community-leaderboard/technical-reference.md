# Community Contribution System and Global Community Leaderboard: technical reference

> **Status (2026-12-22):** implemented on `feat/community-leaderboard`, not merged or deployed. The business rules are in `business-spec.md` (next to this file), the decision in ADR-057 (`docs/SYSTEM_DESIGN.md` section 17), and the operator steps in `docs/runbooks/community-leaderboard-rollout.md`. This file describes the code as built.

## 1. Code map

| Area | Files |
|---|---|
| Migration | `migration/src/m20261221_035136_add_community_contributions.rs` (tables, CHECKs, seed rules, audit CHECKs) |
| Models | `src/models/contribution_*.rs`, `src/models/member_leaderboard_settings.rs`, `src/models/admin_capability_grants.rs` |
| Domain services | `src/services/contributions/`: `access` (capabilities), `admin` and `admin_reads` (admin operations and reads), `evidence` and `evidence_sources`, `hooks`, `idempotency`, `locks` (`EventLocks`), `profile` (contribution page), `queue` (repair markers), `ranking`, `realtime` (per-member topics), `notice_watcher`, `reconcile`, `rules` |
| Runtime switches | `src/services/feature_switches.rs`, `src/controllers/admin_feature_switches.rs` |
| Controllers | `src/controllers/community_leaderboard.rs`, `src/controllers/members.rs` (two contribution routes), `src/controllers/admin_contributions.rs` |
| Views | `src/views/contributions.rs` (TS types in `frontend/src/types/generated/`) |
| Tasks | `contribution_access`, `contributions_backfill`, `contributions_reconcile`, `contribution_evidence_cleanup` (`src/tasks/`) |
| Settings | `settings.contributions` (`src/settings/contributions.rs`) |
| Frontend | `pages/public/LeaderboardPage.tsx`, `pages/public/MemberContributionsPage.tsx`, `components/leaderboard/*`, `components/contributions/*`, `pages/admin/AdminContributionsPage.tsx`, `components/admin/contributions/*`, `components/admin/AdminFeatureSwitchesSection.tsx`, `styles/leaderboard.css` |

## 2. Tables

All tables are created by the one additive migration. `deploy/postgres/harden.sql` revokes `UPDATE, DELETE` on the insert-only tables for `app_runtime`. The repair queue keeps `SELECT, INSERT, DELETE` plus a column `UPDATE (error_code)` grant, because the drain claims markers `FOR UPDATE SKIP LOCKED` and PostgreSQL refuses a row-locking clause without `UPDATE` on at least one column.

| Table | Purpose | Notes |
|---|---|---|
| `contribution_rules` | effective-dated points per kind | insert-only; eight seed rows (`created_by IS NULL`) |
| `contribution_ledger_state` | one row (`id = 1`): `revision`, `public_revision` | the ledger lock (`FOR UPDATE`); both counters grow in the writing transaction |
| `contribution_entries` | the ledger: `award`, `adjustment`, `reversal` rows | insert-only; `event_id ON DELETE SET NULL`, `event_pid` and the title snapshot are kept; unique `(source_type, source_id, kind, source_generation)` for awards |
| `contribution_operations` | one row per admin write, with `request_hash` and the stored `result` | unique `(actor_user_id, idempotency_key)` |
| `contribution_evidence` | file or URL evidence: `pending`, `attached`, `expired` | files stay `pending` for `evidence_pending_minutes` (60) |
| `contribution_backfill_runs` | backfill and report runs, cursor, heartbeat, `stats` | the rollout guard reads the newest `apply` and `report` runs |
| `contribution_reconcile_queue` | durable repair markers written when a hook fails | drained first by `contributions_reconcile` |
| `member_leaderboard_settings` | the member's opt-in | kept while the profile is private |
| `admin_capability_grants` | `contributions.view`, `.manage`, `.configure` per admin | written only by the `contribution_access` CLI |

The two runtime switches are rows of the existing `system_feature_flags` table (`community_leaderboard_enabled`, `ink_theme_enabled`). The migration seeds neither row; boot inserts a missing row from its initial value (`ON CONFLICT DO NOTHING`).

## 3. Endpoints

Every response of these routes carries `Cache-Control: no-store`. The public ones also carry `Vary: Cookie`, including 400, 404 and 429.

**Public** (404 `not_found` while the leaderboard switch is off or the member isn't publicly eligible, except `/config`):

| Route | Rate limit | Response |
|---|---|---|
| `GET /api/v1/community/contributions/config` | `PublicImpactIp` | `ContributionsConfigView { leaderboard_enabled, earliest_period, rules }`; never 404 |
| `GET /api/v1/community/leaderboard?period=all\|year\|month&year=&month=&page=1..1000&page_size=1..100&as_of=` | `PublicImpactIp` | `LeaderboardView` (podium, items from rank 4, `meta`, `list_range`, `ranked_members`, `revision`, `latest_revision`, `snapshot_expired`, `viewer`) |
| `GET /api/v1/members/{id}/contributions?months=12\|24` | `PublicMemberProfileIp` | `ContributionSummaryView`; no `as_of` |
| `GET /api/v1/members/{id}/contributions/history?page=&page_size=1..50` | `PublicMemberProfileIp` | `ContributionHistoryView` |
| `PATCH /api/v1/me/member-profile` | existing | new field `leaderboard_opt_in`; `true` needs a public profile now or in the same request (400 `public_profile_required`) |

`as_of`: a revision that is current, or stopped being current less than 30 minutes ago, is served as is. An older one, or one above the current revision (R3-9), answers 200 at the current revision with `snapshot_expired: true`. Only a negative or non-integer value answers 400 `as_of: invalid_revision`.

**Admin** (`RequireAdmin`, prefix `/api/v1/admin/contributions`; capability in brackets):

| Route | Capability | Step-up |
|---|---|---|
| `GET /access`, `/holders`, `/members`, `/members/{id}`, `/members/{id}/entries`, `/members/{id}/sources`, `/negative-balances`, `/operations`, `/runs`, `/queue`, `/rules` | view (`/access` answers for any admin) | no |
| `GET /evidence/{evidence_id}` | view (a pending file only for its uploader) | no |
| `POST /evidence` (multipart, 10 MiB) | manage | no |
| `POST /members/{id}/entries` (record, adjust) | manage | yes |
| `POST /entries/{id}/reverse`, `POST /entries/{id}/replace` | manage | yes |
| `POST /members/{id}/credit-source` | manage | yes |
| `GET /events/{id}/bulk-candidates`, `POST /events/{id}/bulk-preview` | manage | no |
| `POST /events/{id}/bulk-award` (with `preview_hash`) | manage | yes |
| `POST /rules` (new rule version) | configure | yes |
| `POST /rescore/preview` | configure | no |
| `POST /rescore` | configure | yes |

**Feature switches:** `GET` and `PATCH /api/v1/admin/settings/feature-switches` (`{ switch, enabled }`). Ink needs only `RequireAdmin`. The leaderboard switch needs `contributions.configure` and a step-up proof in both directions; turning it on also needs a completed backfill `apply` run and a later `contributions_reconcile mode:report scope:all` run whose `stats.drift` counters are all 0 (409 `leaderboard_rollout_incomplete` with `errors.missing` from `backfill_apply`, `consistency_report`, `clean_consistency_report`). A no-op PATCH writes no audit row. `GET /theme-init.js` reads the Ink switch.

Every write takes an `idempotency_key` (UUID) and an `internal_reason` (5-1000 characters). A replay with the same actor, key and body returns the stored result without a proof; another body with the same key answers 409 `idempotency_key_reused`. The step-up proof is `admin_security_action`, single-use, read from `X-Step-Up-Token` or the step-up cookie (`step_up::extract_step_up_token`). The browser sends no header: the SPA's identity check stores the proof in the HttpOnly cookie and the retried request consumes it.

## 4. Capabilities

- A grant works only while its holder is an active global admin with a verified e-mail, and with MFA when `require_mfa_for_admins` applies (enforced by `RequireAdmin`). It is read inside the request transaction (`FOR SHARE` on writes) and never cached.
- `cargo loco task contribution_access action:grant|revoke email:<admin> capability:<c> reason:"..."` and `action:list`. No endpoint grants or revokes. Changing a user's role to `user` revokes every grant in the same transaction.
- Admins cannot record, adjust, reverse, replace or credit rows for themselves (403 `contribution_self_adjustment_forbidden`). A bulk award skips the actor; a re-score that touches the actor's rows is refused.
- The central audit log (`GET /api/v1/admin/audit-logs`) returns `contribution.*` and `contribution_rule.*` rows, in the page and in the counts, only to admins with an active `contributions.*` grant (R3-3). `policy.feature_switch_updated` stays visible to every admin.

## 5. Ledger write protocol and lock order

Every ledger writer runs in READ COMMITTED (`services::begin_locking_tx`: `lock_timeout` 3 s); `lock_for_write` refuses another isolation level. The global order (SYSTEM_DESIGN 5.6) puts events before users and the ledger lock last:

1. **Events.** Hooked flows already hold their event `FOR UPDATE`. Every other writer locks the events it writes rows for with `SELECT id FROM events WHERE id = ANY($1) ORDER BY id FOR KEY SHARE` (`EventLocks::key_share`). `reconcile::apply` refuses a row whose `event_id` is not in the locked set.
2. **Admin operations (R3-4).** Validate and hash the request; read the entry, source or members without locks; lock the events `FOR KEY SHARE` in id order; lock the actor and every affected member `FOR SHARE` in one ascending-id query; lock the actor's grants `FOR SHARE`; idempotency pre-check; step-up (`step_up::authorize_in_tx`, consumes the proof); self check; lock the evidence rows `FOR UPDATE` in id order and re-check `status = 'pending' AND uploaded_by = actor AND expires_at > now()` (R3-5, else 404 `evidence_not_found`); then the ledger lock; idempotency re-check; plan; insert the operation, evidence attachment, rows and one audit row; commit; publish.
3. **Ledger lock.** `contribution_ledger_state` `FOR UPDATE`. Source state is read only after it, the revision grows once, and `public_revision` grows when a touched member is publicly eligible.

After the ledger lock a writer takes no row lock other than FK checks (`FOR KEY SHARE` on users, rules, operations, runs, entries, and events it already holds). No ledger writer locks `users` `FOR UPDATE` before the ledger lock. This order does not exclude every cycle: a hook's FK check on `users` can still meet another transaction that locks several `users` rows `FOR UPDATE` and end in `40P01`. The hook's savepoint turns that into a repair marker; the deletion hook, which has no savepoint, answers 503 and the admin retries.

## 6. Hooks and the repair queue

- Hooks run at the end of the source transaction, inside a savepoint: event completion (`complete_past_with_outbox`), offline check-in sync on a completed event (the first check-in of an event re-plans every speaker), volunteer completion, Q&A moderation and topic moderation.
- On error the hook rolls back its savepoint, logs `error`, and inserts a `contribution_reconcile_queue` row (`event_completed`, `check_in_synced`, `volunteer_completed`, `qa_moderated`, `topic_moderated`) in the outer transaction. The source change still commits. A failing enqueue fails the source action.
- Event deletion reverses every sourced award of the event after `hard_delete_with_relations_in_tx`, without a savepoint; its errors fail the deletion (503 through `RETRYABLE_SQLSTATES` `55P03`, `40001`, `40P01`).
- `contributions_reconcile mode:repair scope:recent` runs every 30 minutes: it drains the queue first (any event age), reverses awards still linked to a deleted event, then re-plans events of the last `reconcile_recent_days` (30). `mode:report scope:all` changes nothing and writes `stats.drift.{queue_backlog, missing_award, stale_award, orphaned_award, points_mismatch, invariant_violations}`.
- `contributions_backfill` (dry run by default, `dry_run:false` to apply, batches of 50, `resume`, `max_batches`) uses the same reconciler. Dry runs, reports and previews read in `REPEATABLE READ READ ONLY`.

## 7. Evidence

- Upload (R3-2): validate and normalize in memory (PDF magic bytes; PNG, JPEG and WebP are decoded and re-encoded to WebP, at most 1,920 px on the longest side), insert the `pending` row and commit, then put the object `contribution-evidence/{pid}` outside any transaction. A failed put marks the row `expired` (best effort) and answers 503.
- The route overrides the 1 MiB body limit (`DefaultBodyLimit` and `RequestBodyLimitLayer`, 10,551,296 bytes) and nginx has `location = /api/v1/admin/contributions/evidence` with the same `client_max_body_size`. Too large answers 413 `contribution_evidence_payload_too_large`.
- `contribution_evidence_cleanup` (every 30 minutes) claims expired `pending` rows with `FOR UPDATE SKIP LOCKED LIMIT 200` and deletes their objects after commit.
- `contribution_evidence_cleanup mode:inventory` (daily, 03:50) deletes the objects of `expired` rows and keeps the objects of `pending` and `attached` rows. An object without a row is only logged (`quarantined for restore reconciliation`, `age_hours`, `eligible_after_quarantine`) and never deleted (R3-2), following the quarantine rule of `docs/runbooks/db-restore.md`.
- URL evidence must be public https; the server never fetches it.

## 8. SSE topics

All topics use the `realtime.community` module (the admin topic the `realtime.admin_dashboard` module) and carry no data.

| Topic | Audience | Published by |
|---|---|---|
| `community:leaderboard` | Public | the api process's `ContributionNoticeWatcher` when `public_revision` grew (unthrottled; one notice per tick at most, R3-6); also after commit, throttled to one per 5 s, whenever a member's public visibility changed (profile save, admin suspend and reactivate) |
| `admin:contributions` | AdminOnly | the watcher, when `revision` grew |
| `member:{pid}:contributions` | Public | the writing process after commit, for publicly eligible members |
| `me:contributions` | the affected users | the writing process after commit |

The watcher starts from `Hooks::after_routes`, ticks every `notice_watch_interval_seconds` (15 s in production, 3 s in development, 300 s in test), runs no query while both modules are off, takes a baseline on its first effective tick and again when the counters go down (after a truncate), and logs one `warn` per streak of failed reads. Per-member topics reach browsers only for writes made in the api process; writes from task processes (completion, backfill, repair) show on the next load.

## 9. Errors

| Code | Status | When |
|---|---|---|
| `contribution_capability_required` (`capability`) | 403 | the admin lacks the capability |
| `contribution_self_adjustment_forbidden` | 403 | an operation on the actor's own rows |
| `step_up_required` / `step_up_invalid` | 403 / 401 | a new write without a valid `admin_security_action` proof |
| `contribution_total_negative` (`total_after`) | 409 | a manual operation would leave the all-time total below 0, fallback rows included |
| `contribution_entry_not_reversible` (`reason`) | 409 | the row is a reversal (`is_reversal`) or already reversed (`already_reversed`) |
| `contribution_already_awarded` | 409 | credit source on a source with an active award |
| `contribution_event_not_completed` | 409 | the named event isn't completed |
| `contribution_source_not_entitled` (`condition`) | 409 | credit source on a source that fails a rule |
| `contribution_kind_not_allowed` (`kind`) | 400 | a kind the operation doesn't take |
| `idempotency_key_reused` | 409 | same key, different body |
| `bulk_preview_stale` (`preview`) / `rescore_preview_stale` (`preview`) | 409 | the preview changed; the new one is returned |
| `rescore_too_large` (`limit`) | 409 | more than `rescore_max_rows` (10,000) rows |
| `contribution_rule_version_exists` | 409 | a rule version with the same kind and start exists |
| `contribution_source_not_found` / `evidence_not_found` | 404 | unknown, foreign or expired source or evidence |
| `leaderboard_rollout_incomplete` (`missing`, `drift`) | 409 | the leaderboard switch can't turn on yet |
| `unknown_feature_switch` | 400 | `switch` is not a switch key |
| `contribution_evidence_payload_too_large` | 413 | evidence body over the limit |
| `public_profile_required` (field `leaderboard_opt_in`) | 400 | opt-in without a public profile |
| `invalid_revision`, `invalid_period`, `out_of_range`, `range`, `invalid` | 400 | field errors on `as_of`, `period`, `year`, `month`, `page`, `page_size`, `months` |
| `service_unavailable` | 503 | lock timeouts and other retryable SQLSTATEs, a failed evidence put, decode saturation |

## 10. Privacy notes

- Public listing needs an active account, `public_profile_enabled` and the opt-in. A private profile keeps the stored opt-in; turning the profile back on restores the listing.
- Opting in publishes the name, avatar, totals, rank, events contributed, the breakdown, and the history with event and topic titles, even when attendance history is hidden on the profile. Question texts never appear.
- Public views never contain internal reasons, evidence, actors, operation ids, e-mails, system reasons or reversed rows, and public history items always carry `replaces_earlier_entry: false` (schema test). The owner also sees reversed and replaced rows, struck through and labelled.
- Old board states can't be read beyond the 30-minute `as_of` window, so past totals can't be compared to find removed points.
- The personal data export has a `community_contributions` section with the opt-in and the member's own rows, public fields only.
- Public member avatars keep `public, max-age=86400, immutable` through their own nginx location; owner-preview avatars stay `private, no-store`. This covers every public member avatar, including the ones on existing profile pages (design FR-LB-34, accepted trade-off). A browser or shared cache that fetched an avatar while the profile was public can keep serving that URL for up to 24 hours after the member makes the profile private or opts out. No public page links to it after the change, and the app itself answers `private, no-store` at once. Speaker avatars and sponsor logos already have the same 24-hour window.
