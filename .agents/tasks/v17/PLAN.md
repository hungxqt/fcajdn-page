# v1.7 — Attendee Fallback Registration & Waiting List: implementation contract

Source of truth: `docs/SYSTEM_DESIGN.md` (v1.7 blocks). Read first: 0.14, 2.3.5, 2.3.6, 2.5 (FR-WL-*), 2.6.1 (FR-FBK-*),
6.5, 6.5.1, 6.6.1, 6.11.10, 7.10.1 (I10..I14, R19..R27), 8.5.1, 8.7, 8.8.1–8.8.4, 8.9, 8.11.5, 8.12, **8.21**, **9.13**,
**10.18**, 11.21, 12.2, 13.4.4, 15.11, 19.2.6, 19.3.7. Also `AGENTS.md` and `.claude/skills/loco/` (SKILL.md, doctrine.md).

Where this file and the design disagree, **this file wins** (it records the reconciliation decisions D1..D18), and the
integration step updates the design to match.

Branch: `feat/v1.7-waitlist-fallback`. Workstreams are **strictly sequential** (one shared test DB, Windows exe lock).

## Global rules (all workstreams)

- Never edit an already-applied migration (`m2022*`..`m20261601*`). New migrations only: `m20261701_000001_waitlist_and_speaker_fallback`, `m20261702_000001_waitlist_fallback_notification_types`.
- Raw SQL migrations in the style of `m20261401_000001_attendee_applications.rs` (no BEGIN/COMMIT; `SET LOCAL lock_timeout = '5s'`; `NOT VALID` + `VALIDATE`). `down` is dev-only.
- `registered_count` changes ONLY in API-50 approve (+1) and T5 registered→cancelled (−1). Nothing in v1.7 touches it.
- `waitlisted` and `pending` never consume capacity; they never see `online_url`.
- Global lock order (5.6): `events FOR UPDATE` → `event_participations` (ascending id) → `speaker_submissions` → `speaker_submission_fallbacks` → `attendee_applications` → `users FOR SHARE` (ascending id) → inserts → outbox insert (leaf). **Every** write to an attendee/waitlist row of an event must hold `events FOR UPDATE` first (API-24 keeps `events FOR SHARE`, which conflicts with FOR UPDATE, so it is serialized too).
- Never put `reason`, `attendee_reason`, `review_note`, `promotion_override_reason`, `online_url` in public DTOs, outbox payloads, emails or logs (log lengths/booleans only, as existing code does).
- Self-action guard: an admin can never approve/reject/promote their own attendee/waitlist row (`403 forbidden`, checked before status/idempotency, like existing `lock_application_for_review`).
- Follow existing conventions: services in `src/services/*`, `AppError` in `src/errors.rs`, views in `src/views/*`, `begin_locking_tx`, `fetch_page`, `ValidJson`/`multi_line`, `outbox::enqueue_after_commit` after commit.
- Commit locally at the end of your workstream: `git add <only your paths>` then `git commit -m "v17 ws-N: <summary>"` ending with the line `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>`. **Never stage** `docs/SYSTEM_DESIGN.md`, `install.ps1`, `docs/superpowers/`. Do not push.
- Before you finish: `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, `cargo test` (or the scoped subset stated in your workstream plus the full suite once). Report exactly what ran and its result. Never claim a check you did not run.
- Docker stack is already up (`postgres:55432`, mailpit, minio). Tests run serially (shared DB). Do not run `docker compose down -v`.
- **Build gotcha (this machine):** the shell exports `CC=E:\MSYS2\ucrt64\bin\gcc.exe`, which breaks `aws-lc-sys` linking. Prefix every cargo command with `unset CC;` in Git Bash (do not change any config).
- WS1 notes: entity relations on `attendee_applications` to `users` are `Users1` (reviewed_by) / `Users2` (promoted_by) and there is no `Related<users>` — join on columns. Fallback model: `src/models/speaker_submission_fallbacks.rs` (`IntentStatus`, `OutcomeReason`, `find_by_submission_id[_for_update]`, `find_map_by_submission_ids`). `attendee_applications` constants `SOURCE_TYPE_DIRECT`, `SOURCE_TYPE_SPEAKER_FALLBACK`. `App::truncate` already covers the new table.
- WS2 notes: `services::outbox::{insert_waitlist_joined(db, application_id, source_type), insert_waitlist_promoted(db, application_id, promoted_mode), insert_speaker_fallback_unavailable(db, fallback_id, outcome_reason)}` → `Result<Option<i64>, DbErr>`; enqueue with `outbox::enqueue_after_commit(ctx, id)` after commit. Case A keeps `insert_attendee_application_received`. SPA submission route is `/me/submissions/:submissionId`.
- **WS3 is split:** WS3a = models enum + errors + settings + policies + services (incl. `waitlist.rs`) + service-level tests; WS3b = controllers/routes/views + request tests. WS3a must keep the crate compiling (minimal view adjustments only where a new enum variant forces it).
- Send exactly ONE final report and leave no background processes/timers running.

## Reconciliation decisions

**D1 Auto-promotion (ADR-032).** One helper `waitlist::promote_eligible_in_tx(tx, &mut event) -> Result<Vec<i64 /*outbox ids*/>, AppError>`,
called inside the same transaction, after the main change, by exactly these transitions:
T3 (API-51 pending→rejected), T4 (API-20 pending→cancelled), T5 (API-20 registered→cancelled), and every successful
API-32 update of a `published` event (only a capacity increase can open slots; otherwise it is a no-op).
NOT called by T9 (waitlisted→cancelled), API-69, API-50, speaker transitions, event cancel.
Rules: run only if `event.status = 'published' AND now < starts_at`.
`active_pending_count` = attendee `pending` rows of the event whose user `status = 'active'`.
`slots = max(0, capacity - registered_count - active_pending_count)`.
Candidates: attendee `waitlisted` rows of the event joined to `users.status = 'active'`, `ORDER BY ep.registered_at ASC, ep.id ASC LIMIT slots FOR UPDATE OF ep` (the event lock serializes all writers).
For each: `status 'waitlisted' → 'pending'` (guarded update), `attendee_applications.promoted_at = now(), promoted_by = NULL`, outbox `waitlist.promoted` (payload `promoted_mode = 'auto_fifo'`). Suspended users are skipped and keep their FIFO place.

**D2 Bypass guard.** `eligible_waitlist_count` = attendee `waitlisted` rows of the event with `users.status = 'active'` (plain join, no user lock), read under `events FOR UPDATE`.
API-17 and Fallback Case A require `registered_count < capacity AND eligible_waitlist_count = 0`.
API-17 otherwise → `409 event_full` with `errors = {"capacity": N, "waitlist_available": true}` (the window is open at that point, so it is always `true`; keep the field).

**D3 API-65 join.** As 8.21.1. Precondition `registered_count >= capacity OR eligible_waitlist_count > 0`, else `409 event_not_full`.
Status checks before the guard, in API-17 order: draft→404; cancelled/completed→409 event_not_open_for_registration; window closed→409 (`reason: registration_closed`); then per-user conflicts (`already_waitlisted{registration_id}`, `already_registered`, `already_applied`, `participation_conflict`); then `application_limit_reached` (counts all attendee rows of (event,user) incl. waitlisted); then the guard (`event_not_full`).
API-17 with an existing waitlisted row → `409 already_waitlisted {registration_id}`.

**D4 Fallback activation (API-41).** Inside the reject transaction, after the speaker row becomes `rejected`, if a fallback row is `requested`:
1. event not `published` → `unavailable` (`event_cancelled`/`event_completed`, defensive; reject already requires published);
2. `now >= starts_at` → `unavailable/event_started`;
3. applicant not `active` → `unavailable/applicant_not_active`;
4. another active participation for (event,user) → `unavailable/active_conflict`;
5. attendee rows of (event,user) `>= max_applications_per_event` → `unavailable/application_limit_reached`;
6. `registered_count < capacity AND eligible_waitlist_count = 0` → Case A: new `attendee/pending` + `attendee_applications(source_type='speaker_fallback', source_speaker_submission_id=sub.id, reason=attendee_reason)`, fallback `activated/created_pending`, outbox `attendee_application.received`;
7. else Case B: new `attendee/waitlisted` (`registered_at = now()`) + application (`waitlisted_at = now()`), fallback `activated/created_waitlisted`, outbox `waitlist.joined`.
Unavailable → outbox `speaker_fallback.unavailable`. The rejection always commits. Activation does **not** recheck `registration_closes_at` (grandfathered: the opt-in itself required an open window, ADR-034). Repeat reject on an already rejected speaker: `200`, no fallback work.
API-40 approve: fallback `requested → superseded_approved/speaker_approved`. API-25 withdraw of a `pending` speaker: `requested → cancelled/speaker_withdrawn` (never activates).
API-41 lock order: events FOR UPDATE → all (event,user) participations ORDER BY id FOR UPDATE (includes the speaker row) → speaker_submissions FOR UPDATE → speaker_submission_fallbacks FOR UPDATE → users FOR SHARE → inserts → outbox.

**D5 API-21/24 fields.** `attendee_fallback_requested: bool` (default false), `attendee_fallback_reason: string|null` (validated by the same normalizer/limits as the attendee `reason`, `settings.registration`; error field `attendee_fallback_reason`).
API-21: requested=true requires reason, `now < coalesce(registration_closes_at, starts_at)` (else `409 registration_window_closed_for_fallback`, `errors.reason = "registration_closed"`) and attendee rows of (event,user) `< max_applications_per_event` (else `409 application_limit_reached`). No `event_full` check. requested=false with a non-empty reason → `400 validation_failed`.
API-24 (all existing speaker-edit checks still apply first): `attendee_fallback_requested` omitted → fallback unchanged (a reason without the flag → 400). `false` → `requested → cancelled/user_unchecked` (no-op if none/cancelled). `true`: if row is `requested` → reason optional (absent = keep), updating the reason is allowed even after the registration window closed, `requested_at` unchanged; if row is absent/`cancelled` → reason required, window must be open, quota checked, then insert or reset the row (`requested`, `requested_at = now()`, `resolved_at/outcome_reason = NULL`).

**D6 Fallback view (owner API-21..25, admin API-38..41).** `attendee_fallback` block, always present:
`{ requested, reason, intent_status, effective_status, outcome_reason, requested_at, resolved_at, activated_registration_id, activated_participation_status }`.
No row → `requested:false`, everything else `null`. `requested = (intent_status == 'requested')`. Derived: intent `requested` + event cancelled/completed/started → `effective_status = 'unavailable'`, `outcome_reason = event_cancelled|event_completed|event_started`; otherwise effective = stored. `activated_*` come from the linked participation (`pid`, `status`). `reason` only for owner/admin views (both are private).

**D7 RegistrationView (API-17..20, API-65).** Add `waitlist_position: number|null` (1-based FIFO among eligible active waitlisted rows, only when `status='waitlisted'`, event published and `now < starts_at`, owner active; else null). `application` adds `source_type`, `source_speaker_submission_id` (submission **pid** or null), `waitlisted_at`, `promoted_at`. Never `promoted_by`/override reason. `effective_status`: waitlisted + published + `now >= starts_at` → `waitlist_expired`; waitlisted + cancelled/completed → `event_cancelled`/`event_completed`.

**D8 Admin views.** AdminRegistrationView (API-52/53) `application` adds `source_type`, `source_speaker_submission_id` (pid), `waitlisted_at`, `promoted_at`, `promoted_by {id,name}|null`, `promotion_override_reason`. API-52/API-36 `status` filters accept `waitlisted`. API-36 summary adds `waitlisted` (count of all waitlisted rows of the event).

**D9 EventView (API-15/16).** `registration_window.waitlist_available: bool` = published && window open && (`registered_count >= capacity || eligible_waitlist_count > 0`). `viewer.participation` adds `waitlist_position` (null unless waitlisted). `viewer.can_join_waitlist` = `waitlist_available && participation == null && actor active`. Never expose waitlist totals publicly. Every hard-coded active-status list (`["registered","pending","approved"]`, SQL `IN ('registered','pending','approved')`) must include `'waitlisted'`.

**D10 API-66..69** exactly as 8.21.2–8.21.5. Routes: `GET /api/v1/admin/waitlist`, `POST /api/v1/admin/waitlist/{registration_id}/promote`, `POST /api/v1/admin/waitlist/{registration_id}/reject` (new controller `admin_waitlist.rs`); `POST /api/v1/admin/events/{event_id}/waitlist/promote-next` (in `admin_events.rs`); `POST /api/v1/events/{event_id}/waitlist` (in `registrations.rs`). API-68 `count` default **1**, range `1..=settings.waitlist.max_batch_promote` (50). Admin promotions are not limited by `slots` (a pending row is not a seat; API-50 rechecks). Admin promote sets `promoted_by = admin.id`, payload `promoted_mode = admin_fifo|admin_override`. API-67 idempotent `200` when the row is already `pending` with `promoted_at IS NOT NULL`. API-69 idempotent `200` when already `rejected`; event cancelled/completed → `409 event_not_open_for_registration`; allowed after `starts_at`.

**D11 Errors (12.2).** New `AppError` variants → HTTP 409 unless noted: `AlreadyWaitlisted{registration_id}` (`already_waitlisted`), `EventNotFull` (`event_not_full`), `RegistrationNotWaitlisted{status}` (`registration_not_waitlisted`), `WaitlistFifoViolation{head_registration_id}` (`waitlist_fifo_violation`), `RegistrationWindowClosedForFallback` (`registration_window_closed_for_fallback`, `errors.reason = "registration_closed"`). `EventFull` gains `waitlist_available: Option<bool>` serialized in `errors`. Map constraint violations of `uq_event_participations_active`, `uq_attendee_applications_source_submission`, `uq_speaker_submission_fallbacks_submission` like the existing constraint map (409, never 500).

**D12 Settings.** `settings.waitlist { max_batch_promote: 50, override_reason_max_length: 500 }` in every `config/*.yaml`; boot validation ranges `1..=100` and `1..=500`.

**D13 Notifications (10.18).** New outbox types `waitlist.joined`, `waitlist.promoted`, `speaker_fallback.unavailable`; email types `waitlist_joined`, `waitlist_promoted`, `speaker_fallback_unavailable`. Single-recipient, transactional (no preferences, no unsubscribe header), v1.6 ownership policy honored at dispatch and recheck. Dedupe keys `waitlist_joined:<application_id>`, `waitlist_promoted:<application_id>`, `speaker_fallback_unavailable:<fallback_id>` (same key in outbox and email tables). Payloads: `{application_id, source_type}`, `{application_id, promoted_mode}`, `{fallback_id, outcome_reason}`. Fallback Case A reuses `attendee_application.received` with the unchanged payload `{application_id}`; the renderer reads `attendee_applications.source_type` and adds one fallback sentence. Recheck before send (expected current state): joined → participation `waitlisted`; promoted → participation `pending` and `promoted_at IS NOT NULL`; unavailable → fallback `intent_status = 'unavailable'` (skip reason `fallback_status_changed`) and it does **not** skip on event status. Promoted mail must say: "đang chờ Admin xét duyệt, chưa phải vé/suất chính thức". No worker or scheduler job is added.

**D14 Migrations** exactly as 19.2.6 (two files). `ck_event_participations_cancel` unchanged.

**D15 Reconciliation (19.3.7).** Add to `deploy/monitoring/queries.sql` and to the `check_registration_counters` task (warn-level findings, existing style): (a) promotion stall: published future event with `capacity - registered_count - active_pending_count > 0` and eligible waitlisted rows; (b) fallback stuck: `intent_status='requested'` whose speaker row is `rejected`; (c) `activated` fallback whose participation's application `source_speaker_submission_id` ≠ the fallback's submission; (d) existing counter checks unchanged (`registered_count = COUNT(registered)`).

**D16 Frontend.** Vietnamese UI, existing components/tokens (`docs/UI_DESIGN/DESIGN.md`). Status labels (`frontend/src/lib/format.ts` or equivalent):
Speaker `pending` "Đơn trình bày đang chờ duyệt", `approved` "Đã được duyệt trình bày", `rejected` "Đơn trình bày bị từ chối";
fallback `requested` "Đã đăng ký dự phòng tham dự", `activated`+pending "Đơn tham dự dự phòng đang chờ duyệt", `activated`+waitlisted "Đang trong danh sách chờ", `unavailable` "Không thể đăng ký tham dự", `cancelled` "Đã hủy dự phòng", `superseded_approved` "Không cần dự phòng (đã được duyệt trình bày)";
attendee `waitlisted` "Danh sách chờ", `waitlist_expired` "Danh sách chờ đã hết hạn", `pending` "Đang chờ duyệt", `registered` "Đã được duyệt tham dự", `rejected` "Đơn tham dự bị từ chối".
Required notices: waitlist does not guarantee admission; promotion ≠ approval; attendance is confirmed only after Admin approval.

**D17 Promotion is not a seat.** Every API/UI/email text about promotion must say the application is awaiting review and does not reserve a seat.

**D18 Abuse controls.** Reuse `settings.registration.max_applications_per_event` for API-17, API-65, fallback opt-in and fallback activation; no new rate limiter.

## Workstreams (sequential)

### WS1 — Schema & models (Sonnet)
Owns: `migration/src/{m20261701_000001_waitlist_and_speaker_fallback.rs, m20261702_000001_waitlist_fallback_notification_types.rs, lib.rs}`, `src/models/_entities/*` (regenerate with `cargo loco db entities` against the migrated dev DB, or hand-edit to identical generator output; keep existing custom files untouched), new `src/models/speaker_submission_fallbacks.rs` (+ `src/models/mod.rs`), `src/models/attendee_applications.rs` (field helpers only; also fix its hard-coded active-status SQL to include `waitlisted`), `deploy/postgres/harden.sql` (`REVOKE DELETE ON speaker_submission_fallbacks FROM app_runtime`), `tests/migration/*`, `tests/models/*`.
Do NOT add `RegistrationStatus::Waitlisted` (WS3 does). Must leave the whole crate compiling and every existing test passing.
Acceptance: migrations up on a fresh DB; migration tests (follow `tests/migration/tc_mig.rs` + harness) prove: CHECK accepts `waitlisted` for attendee only; active unique index includes waitlisted (second waitlisted/pending for same (event,user) rejected); FIFO index exists; historical attendee_applications get `source_type='direct'`; source pair/promotion CHECKs; fallback table CHECKs (resolution pair, activation pair, outcome enum, reason length) and uniques; outbox/email type CHECKs accept the new types. Model unit tests for the fallback model helpers (find by submission for update, find map by submission ids).

### WS2 — Notifications (Sonnet)
Owns: `src/models/{outbox_events.rs, email_notifications.rs}`, `src/services/{outbox.rs, email_notifications.rs}`, `src/mailers/event_notifications.rs` + new template dirs `src/mailers/event_notifications/{waitlist_joined,waitlist_promoted,speaker_fallback_unavailable}/` (+ fallback sentence in `attendee_application_received`), `src/workers/outbox_dispatch.rs`, `src/services/admin_notifications.rs`/`src/services/ops.rs` only if they enumerate types, `tests/workers/*`.
Provide insert functions used later by WS3 (inside caller tx, `ON CONFLICT (dedupe_key) DO NOTHING RETURNING id`): `insert_waitlist_joined(db, application_id, source_type)`, `insert_waitlist_promoted(db, application_id, promoted_mode)`, `insert_speaker_fallback_unavailable(db, fallback_id, outcome_reason)`.
Acceptance (tests seed rows with raw SQL; WS1 schema allows `waitlisted` and fallback rows): dispatch creates exactly one email row per outbox row (retry/re-dispatch idempotent); ownership policy ON blocks unproven recipients at dispatch and recheck; recheck skips with `application_status_changed`/`fallback_status_changed`; unavailable mail is not skipped on started/cancelled event; rendered subject/text/html contain no reason/review_note/override text; html escapes names/titles; promoted mail contains the "not a seat" sentence.

### WS3 — Services, API, views (Sonnet; largest)
Owns: `src/models/event_participations.rs` (enum `Waitlisted`, effective statuses, active lists), `src/services/{participation.rs, speaker_submissions.rs, events.rs, registrations.rs, waitlist.rs (new), mod.rs}`, `src/errors.rs`, `src/authz/policies.rs`, `src/settings.rs`, `config/*.yaml`, `src/controllers/{registrations.rs, admin_registrations.rs, admin_waitlist.rs (new), admin_events.rs, speaker_submissions.rs, admin_speaker_submissions.rs, events.rs, mod.rs}`, `src/app.rs` (routes), `src/views/*`, `tests/requests/*` (new `waitlist.rs`, `speaker_fallback.rs`; update existing expectations only where v1.7 intentionally changes them, e.g. `event_full` errors payload).
Implements D1–D12, D17, D18. Generate the new controller with `cargo loco generate controller admin_waitlist --api` if it helps, then edit.
Acceptance: request tests for every row of 9.13.4 and FR-WL/FR-FBK: fallback opt-in/edit/uncheck/window-closed/quota; approve→superseded (no attendee row); withdraw→cancelled; reject Case A/B/C (+ grandfathered after `registration_closes_at`); repeat reject no duplicate; API-17 bypass guard; API-65 all errors; leave waitlist (API-20); auto-promote on T3/T4/T5/API-32 with slot formula and suspended skip; API-66 filters/fifo_position; API-67 FIFO violation/override/self 403/idempotency; API-68 count/self 403; API-69; approve of promoted row increments count once; `registered_count` invariant checked after each scenario; private fields absent from public/owner DTOs. Full `cargo test` green.

### WS4 — Concurrency, E2E, reconciliation (Sonnet)
Owns: `tests/services/waitlist_concurrency.rs` (new, `Barrier` style of `tests/services/registration_concurrency.rs`), `tests_e2e/**` (new tier4 scenario(s) + any tier1/2 additions), `src/tasks/check_registration_counters.rs`, `deploy/monitoring/queries.sql`, `deploy/restore.sh` (active-status list), `tests/tasks/*`.
Concurrency tests (each asserts no duplicate active row, `registered_count = COUNT(registered) <= capacity`, at most one fallback activation): speaker reject vs attendee apply (same user / other user taking last seat); speaker reject vs last-seat approval; N parallel approvals for 1 seat; attendee cancel vs promote-next; duplicate reject requests; parallel promote-next; event cancel vs pending/waitlist transitions; capacity decrease vs waitlist promotion; double API-65.
E2E: rejected-speaker-with-fallback → waitlist → seat frees → promoted pending → admin approves → registered (counts checked at every step); approved speaker never gets an attendee row.

### WS5 — Frontend (Sonnet)
Owns: `frontend/src/**`. Types (`types/api.ts`), API client (`lib/api.ts`), labels, `SubmissionForm.tsx` (checkbox unchecked by default + reason field with counter, shown only when checked; disabled with explanation when the registration window is closed and the fallback is not already requested), `MySubmissionDetailPage.tsx` (fallback outcome + link to resulting registration), event detail / `ParticipationModal` / `RegistrationApplicationModal` (join-waitlist flow; on `409 event_full` with `waitlist_available` offer waitlist without losing the typed reason), `MyParticipationsPage.tsx` (waitlist status, position, leave), admin: waitlist page (API-66, filters, pagination, promote/override/reject dialogs, promote-next), registration queue/detail (`waitlisted` filter, source badge, promotion audit), admin submission detail (fallback block), routes/nav in `App.tsx`/`AppShell.tsx`.
Acceptance: Vitest tests for the new flows (`components/__tests__/WaitlistAndFallback.test.tsx`), `npm run lint`, `npx tsc -b`, `npm test`, `npm run build` all pass. Prevent double submit (disable while pending), loading/error/retry states, accessible labels (`aria-live` for status changes, label/for, error text linked with `aria-describedby`).

### Integration (Opus)
Opus review of WS2+WS3 (and WS4/WS5 diffs), fix BLOCKER/MAJOR via the worker, full verification run, design status labels → Implemented/Verified only for what ran, `REPORT.md`.
