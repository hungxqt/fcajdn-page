# Opus review of dfd4ae7..f75c2b4 (ws-1, ws-2, ws-3a) — pending fixes

No BLOCKER.

## MAJOR
- M1 `src/services/waitlist.rs:404-407` (`promote_eligible_in_tx`): locks candidate `users FOR SHARE` in a second batch after the caller already holds user locks (T3 `lock_application_for_review`, API-32 `lock_actor_and_optional_speaker_for_share`) → lock-order inversion vs `admin_users` (`change_role_with_avatar`, `suspend_with_avatar`) → possible 40P01. Fix: drop the candidate user lock in auto mode (promoted_by = NULL, no FK to protect; active filter is the plain join).

## MINOR
- m1 `speaker_submissions.rs:236-241` `parse_edit_fallback`: `requested=true` + empty/whitespace reason on a `requested` row must mean "keep" (D5), currently 400.
- m2 `models/attendee_applications.rs:228` `pending_oldest_age_secs`: use `COALESCE(a.promoted_at, ep.registered_at)`; decide queue ordering for promoted rows (keep FIFO by registered_at — document).
- m3 `m20261701` attendee_applications CHECKs not NOT VALID + VALIDATE (rule compliance only; same tx). Migration not applied anywhere shared yet → may be amended before merge.
- m4 `deploy/restore.sh:210`, `deploy/monitoring/queries.sql:161` active list lacks `waitlisted` (WS4).
- m5 auto-promotion may promote the acting admin's own row (FIFO-fair; approval still needs another admin) → document as intended.

## Test gaps
1. suspended pending excluded from active_pending_count
2. no promotion after starts_at on T3
3. D4 multi-condition Case C ordering
4. after-commit enqueue not asserted (only outbox row counts)
5. API-68 with admin suspended in DB but valid JWT
