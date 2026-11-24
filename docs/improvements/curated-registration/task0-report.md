> Produced on 2026-11-20 by a read-only automated pass over `main` (HEAD `7fa297d`). The blockers B1 and B2 and the majors M1, M2 and M3 were re-verified by hand against the code; every other line is unverified and must be rechecked before it is relied on. Baseline test results are recorded in the plan (Task 0).

# Task 0 report: baseline verification and inventory (curated registration)

Scope: read-only. No repository file was modified; no cargo, npm, git write or build command was run. Evidence is `file:line` relative to `D:\NguyenTP\Community\fcajdn-page`. Items I could not verify are marked NOT VERIFIED.

## 1. Git and migration state

- HEAD: `7fa297d3d3f3253cd5d29590e0da2f6a7f66fed2` (short `7fa297d`), branch `main`. Subject: `docs(improvements): group the curated registration notes and plan in one folder (#9)`.
- The plan's baseline `93a3249` (plan line 49) is an ancestor of HEAD (`git merge-base --is-ancestor` succeeds). Its subject: `refactor(finding13): modularize backend services, settings, and add characterization tests`.
- `git status --short`: empty (working tree clean).
- Migrations registered in `migration/src/lib.rs` (`fn migrations()`, lines 45-77), in registration order. **33 registered**:
  1. m20220101_000001_users (lib.rs:45)
  2. m20261201_000001_extend_users (:46)
  3. m20261215_000001_speakers (:47)
  4. m20261220_000001_events (:48)
  5. m20261225_000001_event_registrations (:49)
  6. m20261230_000001_notifications (:50)
  7. m20261301_000001_event_participations (:51)
  8. m20261302_000001_backfill_speakers (:52)
  9. m20261303_000001_transition_user_roles (:53)
  10. m20261304_000001_speaker_submission_files (:54)
  11. m20261305_000001_contract_legacy_speaker (:55)
  12. m20261306_000001_add_participation_user_event_index (:56)
  13. m20261401_000001_attendee_applications (:57)
  14. m20261402_000001_attendee_notification_types (:58)
  15. m20261501_000001_account_verification_and_ownership (:59)
  16. m20261502_000001_user_avatars (:60)
  17. m20261601_000001_email_ownership_policies (:61)
  18. m20261701_000001_waitlist_and_speaker_fallback (:62)
  19. m20261702_000001_waitlist_fallback_notification_types (:63)
  20. m20261117_150421_add_event_tickets_and_check_ins (:64)
  21. m20261801_000001_speaker_and_event_lifecycle_notifications (:65)
  22. m20261802_000001_event_agenda_and_slide_sharing (:66)
  23. m20261803_000001_event_reminder_notifications (:67)
  24. m20261804_000001_add_event_check_ins_user_index (:68)
  25. m20261805_000001_add_post_event_feedback (:69)
  26. m20261901_000001_unified_capacity_priority_and_extra_slots (:70)
  27. m20261902_000001_extra_slot_and_stalled_alert_notifications (:71)
  28. m20261117_000001_add_admin_audit_logs (:72)
  29. m20261118_000001_add_event_banners (:73)
  30. m20261118_140000_add_vietnamese_trgm_search (:74)
  31. m20261118_150000_add_etag_to_speaker_submission_files (:75)
  32. m20261119_000001_add_email_change_and_account_deactivation (:76)
  33. m20261119_000001_speaker_revocation_and_revision_controls (:77)
  - The `// inject-above` marker is at lib.rs:78.
- Migration files not registered in lib.rs: **none** (33 `.rs` files besides `lib.rs`; each name appears in `fn migrations()`).
- Registration order is NOT chronological: the m20261117, m20261118 and m20261119 files are registered after m20261902 and m20261702 (lib.rs:64, 72-77). Consequence for the outbox and e-mail allowlists: see section 6, M2.
- Loco job-queue table, not created by any migration: `pg_loco_queue` (created by loco-rs at boot: `loco-rs-1.3.1/src/bgworker/pg.rs:55`, `:288-308`). Deployment puts it in schema `loco_queue`, owned by role `app_queue` (`deploy/postgres/roles.sql:35-37`).

## 2. Verification of plan section 1.1 (20 rows)

Legend: CONFIRMED = the row matches the code. PARTLY = matches with a material omission. CONTRADICTED = the code says something else.

| # | Plan row | Verdict | Evidence (file:line) and what the code actually does |
|---|---|---|---|
| 1 | Active-row unique index | CONFIRMED | `migration/src/m20261119_000001_speaker_revocation_and_revision_controls.rs:40-43` creates `uq_event_participations_active ON event_participations (event_id, user_id) WHERE status IN ('registered','pending','waitlisted','revision_requested','approved')`, with no `participation_type` predicate. `src/errors.rs:1101-1106` maps `("23505","uq_event_participations_active")` to `ParticipationConflict`. |
| 2 | Capacity CHECKs | CONFIRMED, with corrections | `ck_events_general_registered_range` is `general_registered_count >= 0 AND <= capacity` (`migration/src/m20261901_000001_unified_capacity_priority_and_extra_slots.rs:34-35`). `ck_events_venue_capacity_limit` (`m20261901:42-49`) is `venue_capacity_limit IS NULL OR (BETWEEN 1 AND 100000 AND capacity + allocated_extra_count + extra_registered_count <= venue_capacity_limit)`; it does not reference `registered_count`. `ck_events_approved_speaker_count_range` (`migration/src/m20261301_000001_event_participations.rs:31-32`) is `approved_speaker_count >= 0 AND (max_speakers IS NULL OR approved_speaker_count <= max_speakers)`; the `>= 0` part is not in the plan. `ck_event_participations_capacity_source` (`m20261901:77-87`): a registered attendee needs `'general'` or `'targeted_extra'`; cancelled may be NULL or either; waitlisted, pending and rejected need NULL. `admin_approve` raises `SpeakerQuotaExceeded` at `src/services/speaker_submissions/admin_review.rs:509-514`. Extra: `ck_events_registered_count_range` was already dropped (`m20261901:56`); `src/errors.rs:1135` still maps that dead name. |
| 3 | Attendee apply | CONFIRMED | `src/services/participation/apply.rs:26-70` (`check_attendee_conflicts`): speaker `pending` or `approved` gives `ParticipationConflict` (`:51-61`). There is no arm for `rejected`, so a rejected person can re-apply. The quota counts every attendee row (`:33-35`, `:140-143`); the configured value is 5 (`config/development.yaml:186`, `config/production.yaml:224`, `config/test.yaml:117`). `EventFull` is returned when `general_registered_count >= capacity` or an eligible waitlist exists (`:148-155`). |
| 4 | Speaker submit | CONFIRMED | `src/services/speaker_submissions/proposals.rs:125-151` rejects when any `ACTIVE_STATUSES` participation exists (an attendee row gives `ParticipationConflict`, a speaker row gives the speaker conflict). Fallback fields: `proposals.rs:38-40`, `:88-90`, `:153-156`, `:180`. |
| 5 | Speaker approve/reject | PARTLY | `admin_approve` (`src/services/speaker_submissions/admin_review.rs:412`) locks the event (`:441-446`) and the speaker participation row (`:449-452`), not all `(event,user)` rows. It is blocked from `starts_at` at `:502-503`. `admin_reject` (`:576`) locks all rows with `find_all_for_update` (`:624-625`) and calls `activate_fallback` (`:690`). `admin_revoke` (`:168`, lock at `:200`) and `admin_request_changes` (`:293`, lock at `:328`) use `lock_submission_for_admin_action` (`:112-140`), which locks one participation row. |
| 6 | Cancel / reject side effects | CONFIRMED | `src/services/participation/cancel.rs:182` sets `promote = true` for a pending cancel; `:245-246` runs `waitlist::promote_eligible_in_tx`. `cancel.rs:101-103` returns `RegistrationNotActive{status:"rejected"}`. `cancel.rs:188-190` enforces `cancellation_deadline` for `registered` rows. `src/services/participation/review.rs:720-724` enqueues `attendee_application.reviewed` immediately on reject; `:744-746` runs FIFO promotion for a general pending reject. |
| 7 | Owner views | CONFIRMED | `src/views/registrations.rs:51-60` (`MyRegistrationApplicationView`, with `reviewed_at` and `review_note`) and `:88-146` (`RegistrationView`: `status`, `effective_status`, `can_cancel_until`, `registered_at`, `review_note` at `:131`). API-18 status filter: `src/controllers/registrations.rs:29,59` and `src/services/participation/queries.rs:192-193` (raw filter, no masking). `ViewerView.participation: Option<ViewerParticipationView>` (`src/views/events.rs:110-127`). `.one()` over `ACTIVE_STATUSES`: `src/services/events/queries.rs:381-388`, `:530-539`, `:660-668`; `src/services/submission_files/download.rs:265-276`. |
| 8 | Public/admin views | CONFIRMED | `src/views/events.rs:140-141` (`EventView` `registered_count` and `seats_remaining` are non-optional `i32`), `:251-253` (`EventSummaryView`), `:352` (`AdminEventView` embeds `EventView::new`). `venue_capacity_limit` appears only in admin views (`:334`, `:406`). `waitlist_available` (`:73`, `:79`) and `can_join_waitlist` (`:126`) exist. |
| 9 | Tickets and check-in | CONFIRMED | `migration/src/m20261117_150421_add_event_tickets_and_check_ins.rs:22` (`participation_id BIGINT NOT NULL UNIQUE`), `:42` (`uq_event_check_ins_person UNIQUE (event_id, user_id)`). `src/models/event_tickets.rs:194-202` (`is_admissible_participation`: attendee `registered` or speaker `approved`), evaluated live at `:221-225` and `:278-280`. |
| 10 | Existing no-show | CONFIRMED | `src/models/event_check_ins.rs:715` (`batch_user_attendance_summaries`). The SQL is restricted to `e.status = 'completed'` (`:735`) and attendee `registered` rows that have a ticket (`:739-748`). Callers: `src/services/admin_users.rs:352`, `src/services/participation/queries.rs:1046`, `src/services/waitlist.rs:900`. |
| 11 | Other CHECK allowlists | CONFIRMED | `attendee_applications.source_type IN ('direct','speaker_fallback')` and `ck_attendee_applications_source_pair` (`migration/src/m20261701_000001_waitlist_and_speaker_fallback.rs:52-56`). `ck_attendee_applications_reason` is 10..1000 (`m20261401_000001_attendee_applications.rs:44`). Outbox and e-mail allowlists: the effective values come from `m20261119_000001_speaker_revocation_and_revision_controls.rs` (outbox list about `:46-70`, e-mail list about `:69-90`), which runs last in registration order (lib.rs:77); see M2. `ck_admin_audit_logs_action` (`m20261117_000001_add_admin_audit_logs.rs:25-37`) and `ck_admin_audit_logs_action_target_pair` (`:41-46`). |
| 12 | Roles and grants | CONFIRMED, with one gap | `deploy/postgres/harden.sql:7` (REVOKE DELETE on `event_participations`, `attendee_applications`, `speaker_submissions`, `speaker_submission_files`, and also `users`, `speaker_applications`), `:11` (`event_banners`), `:13` (`admin_audit_logs` UPDATE, DELETE), `:19` (`speaker_submission_fallbacks`), `:21` (feedback tables), `:25` (`event_capacity_audits`, `attendee_approval_priority_audits` UPDATE, DELETE), `:27` (`event_extra_slot_allocations`), `:30` (`speaker_applications`, `speaker_profiles` INSERT, UPDATE, DELETE). Gap (PARTLY): `events`, `event_tickets`, `event_check_ins`, `outbox_events` and `email_notifications` are not revoked; the app purges them (`harden.sql:3-5`). |
| 13 | Legacy callers beyond apply/cancel/review | CONFIRMED | `src/services/admin_users.rs:455` (`reconcile_user_waitlists_after_commit`), `:500` (`auto_promote_fifo_in_tx`), `:574` (call). `src/services/identity.rs:1585-1593` (deactivation: `deactivate_attendee_participation_in_tx` returns promoted ids). `src/services/events/lifecycle.rs:317-318` and `:561-562`, `:600` (auto-FIFO after capacity change and after update); `:745-750` (`cancel` voids extra slots). `src/services/outbox/published_fanout.rs:291` (`'waitlisted'` literal). `src/services/email_notifications/recheck.rs:101`, `:801-845`. `src/services/admin_manual_emails.rs:480-495`, `:1264`, `:1715-1723`. `src/controllers/registrations.rs:161` (`POST /events/{event_id}/waitlist`). `src/controllers/admin_events.rs:831-858` routes `/capacity` (GET, PATCH), `/extra-slots` (GET, POST) and `/waitlist/promote-next` (POST); handlers at `:591`, `:610`, `:636`, `:647`, `:672`. |
| 14 | Invariant queries | PARTLY | Duplicate-active query (GROUP BY event_id, user_id HAVING count(*) > 1 over `registered, pending, waitlisted, approved, revision_requested`, not partitioned by type): `src/models/attendee_applications.rs:316-320` and `:355-356` (`reconcile_invariants` at `:283`), called from `src/tasks/check_registration_counters.rs:47`. `deploy/restore.sh:211-212`, `:276`, `:282`. `deploy/monitoring/queries.sql:170-171`, `:210`, `:217` (`:198-199` is `HAVING count(*) > 5`, a different check). Not present: `src/services/ops.rs` has no duplicate query; it has counter checks at `:551-560` (`registered_count` vs registered attendee rows; `approved_speaker_count` vs approved speakers). |
| 15 | Alert and settings | CONTRADICTED (callers); CONFIRMED (settings) | `emit_stalled_pending_alerts` (plural) is defined at `src/services/ops.rs:649` and called from `src/tasks/reconcile_waitlist.rs:138` **and** `src/tasks/ops_report.rs:34-35`. The plan's "only from reconcile_waitlist" is wrong. `WaitlistSettings` fields are read outside the waitlist code: `pending_review_threshold_hours` (`src/services/events/queries.rs:105,133,220,289`; `src/services/participation/queries.rs:585`; `src/services/ops.rs:576,711`; `src/services/email_notifications/recheck.rs` ; `src/workers/outbox_dispatch.rs:184`), `max_venue_capacity` (`src/services/events/lifecycle.rs:203`; `src/services/events/validation.rs:218`), `stalled_alert_cooldown_hours` (`src/services/ops.rs:655`). The `settings.waitlist` blocks are in `config/development.yaml:187-196`, `production.yaml:225-234`, `test.yaml:118-127` and `test_queue.yaml:116-125`. Scheduler entries exist only in `development.yaml:123-126` and `production.yaml:163-166`; `test.yaml` and `test_queue.yaml` have no `scheduler:` key (PARTLY). |
| 16 | Admin alert e-mails | CONFIRMED | One outbox row fanned out with lease and cursor: `src/services/outbox/published_fanout.rs:452-572` (`fan_out_admin_stalled_alert_batch_in_tx`). Recipients: `role = 'admin' AND status = 'active' AND email_verified_at IS NOT NULL` (`:499-503`). Render-time recheck: `src/services/email_notifications/recheck.rs:351-354` skips every type except `event_cancelled` and `speaker_fallback_unavailable` unless the event is `published`; the `AdminStalledPendingAlert` branch is `:801-845`. |
| 17 | Profile | CONFIRMED | No occupation, school, experience, job title, company or link column or code exists (case-insensitive search over `src`, `migration`, `frontend/src`: no hits). `PATCH /api/v1/me` takes only `name` (`src/controllers/me.rs:39-49`, route `:317`, handler `:138-151`). `speaker_profiles` has `headline`, `bio`, `expertise`, `links` (`src/models/_entities/speaker_profiles.rs:13-18`). The other plan, `docs/superpowers/plans/2026-11-18-reusable-speaker-profiles-and-portfolio.md:9,28,73-95`, adds `users.linkedin_url VARCHAR(512)` with an https CHECK, plus `headline`, `github_url` and `website_url`. The plan's T-10 collision claim is correct. |
| 18 | E-mail templates | CONFIRMED | `SpeakerSubmissionReviewedMail` has no `review_note` field (`src/mailers/event_notifications.rs:173-185`). The test asserts absence: `event_notifications.rs:1372-1373`. Attendee rejection text: `src/mailers/event_notifications/attendee_application_reviewed/text.t:5-6` and `html.t:7` ("xem phản hồi chi tiết từ quản trị viên trong ứng dụng"). No QR code or image in the `attendee_application_*` templates (grep). |
| 19 | Tests | CONFIRMED | `tests/support/mod.rs:205-220` (`event_insert_sql`) has no `venue_capacity_limit`. Legacy suites exist under `tests/migration/tc_mig*.rs`, `tests/queue/db_roles.rs`, `tests/workers/*waitlist*` and `*extra_slot*`, `tests/tasks/reconcile_waitlist.rs`, and `tests_e2e/tier4_real_world/scenarios.rs` (17 hits). |
| 20 | Legacy size | CONTRADICTED (count) | "182 files mention waitlist/fallback/extra-slot" is not reproduced. With the pattern `waitlist|fallback|extra[ _-]slot` (case-insensitive): 208 files under `src`, `tests`, `tests_e2e`, `frontend/src`, `migration`, `config` and `deploy`; 483 when `docs` and `.agents` are included. The "about 5,200 lines" figure: the 14 files in section 3.3 total 5,976 lines; the basis of the plan's figure is NOT VERIFIED. |


## 3. Exact legacy inventory for Phase 2

Counting method: case-insensitive grep; "hits" are matching lines. Pattern S = waitlist, fallback, extra_slot / extra-slot / extra slot, approval_priority, event_capacity_audit, promot, general_registered_count, extra_registered_count, allocated_extra_count, capacity_source, CapacitySource, QueueCategory, cancellation_deadline, reconcile_waitlist, WaitlistSettings, waitlist_available, can_join_waitlist, CancellationWindowClosed, WithdrawalWindowClosed, SpeakerQuotaExceeded, EventFull, api_fallback. Pattern S has false positives, listed in 3.12.

### 3.1 Rust source files (src, pattern S)

| File | Hits |
|---|---|
| `src/app.rs` | 14 |
| `src/authz/policies.rs` | 44 |
| `src/controllers/admin_events.rs` | 32 |
| `src/controllers/admin_extra_slots.rs` | 8 |
| `src/controllers/admin_speaker_submissions.rs` | 21 |
| `src/controllers/admin_waitlist.rs` | 23 |
| `src/controllers/events.rs` | 5 |
| `src/controllers/mod.rs` | 2 |
| `src/controllers/registrations.rs` | 10 |
| `src/controllers/speaker_submissions.rs` | 32 |
| `src/errors.rs` | 180 |
| `src/mailers/auth.rs` | 1 |
| `src/mailers/event_notifications.rs` | 72 |
| `src/models/_entities/attendee_applications.rs` | 13 |
| `src/models/_entities/attendee_approval_priority_audits.rs` | 1 |
| `src/models/_entities/event_capacity_audits.rs` | 5 |
| `src/models/_entities/event_extra_slot_allocations.rs` | 1 |
| `src/models/_entities/event_participations.rs` | 7 |
| `src/models/_entities/events.rs` | 10 |
| `src/models/_entities/mod.rs` | 4 |
| `src/models/_entities/prelude.rs` | 4 |
| `src/models/_entities/speaker_submission_fallbacks.rs` | 1 |
| `src/models/_entities/speaker_submissions.rs` | 4 |
| `src/models/_entities/users.rs` | 2 |
| `src/models/admin_audit_logs.rs` | 14 |
| `src/models/attendee_applications.rs` | 47 |
| `src/models/attendee_approval_priority_audits.rs` | 18 |
| `src/models/email_notifications.rs` | 55 |
| `src/models/event_capacity_audits.rs` | 12 |
| `src/models/event_extra_slot_allocations.rs` | 18 |
| `src/models/event_participations.rs` | 82 |
| `src/models/events.rs` | 69 |
| `src/models/mod.rs` | 4 |
| `src/models/outbox_events.rs` | 63 |
| `src/models/speaker_submission_fallbacks.rs` | 53 |
| `src/models/speaker_submission_files.rs` | 1 |
| `src/models/user_avatars.rs` | 1 |
| `src/services/admin_audit_logs.rs` | 2 |
| `src/services/admin_manual_emails.rs` | 55 |
| `src/services/admin_users.rs` | 10 |
| `src/services/email_notifications/recheck.rs` | 54 |
| `src/services/events/lifecycle.rs` | 43 |
| `src/services/events/mod.rs` | 1 |
| `src/services/events/queries.rs` | 51 |
| `src/services/events/validation.rs` | 15 |
| `src/services/icalendar.rs` | 4 |
| `src/services/identity.rs` | 8 |
| `src/services/mod.rs` | 1 |
| `src/services/ops.rs` | 60 |
| `src/services/outbox/mod.rs` | 22 |
| `src/services/outbox/published_fanout.rs` | 1 |
| `src/services/outbox/single_recipient.rs` | 29 |
| `src/services/participation/apply.rs` | 9 |
| `src/services/participation/cancel.rs` | 48 |
| `src/services/participation/queries.rs` | 73 |
| `src/services/participation/review.rs` | 50 |
| `src/services/participation/validation.rs` | 1 |
| `src/services/speaker_submissions/admin_review.rs` | 47 |
| `src/services/speaker_submissions/fallback.rs` | 76 |
| `src/services/speaker_submissions/mod.rs` | 4 |
| `src/services/speaker_submissions/proposals.rs` | 54 |
| `src/services/submission_files/upload.rs` | 6 |
| `src/services/tokens.rs` | 1 |
| `src/services/waitlist.rs` | 293 |
| `src/settings/mod.rs` | 7 |
| `src/settings/participation.rs` | 37 |
| `src/settings/production_guard.rs` | 5 |
| `src/tasks/check_registration_counters.rs` | 29 |
| `src/tasks/create_admin.rs` | 1 |
| `src/tasks/mod.rs` | 1 |
| `src/tasks/reconcile_waitlist.rs` | 25 |
| `src/views/admin.rs` | 11 |
| `src/views/events.rs` | 69 |
| `src/views/extra_slots.rs` | 6 |
| `src/views/mod.rs` | 2 |
| `src/views/registrations.rs` | 56 |
| `src/views/speaker_submissions.rs` | 32 |
| `src/views/waitlist.rs` | 35 |
| `src/workers/outbox_dispatch.rs` | 7 |

Distinct Rust files: 79; total hits: 2274.

### 3.2 Controllers and routes (method, path, handler, file:line)

| Method and path | Handler | Location | Status for Phase 2 |
|---|---|---|---|
| POST /api/v1/events/{event_id}/waitlist | join_waitlist | `src/controllers/registrations.rs:161` | Legacy, delete |
| GET /api/v1/admin/waitlist | index | `src/controllers/admin_waitlist.rs:108-111` | Legacy, delete (whole controller file) |
| POST /api/v1/admin/waitlist/{registration_id}/promote | promote | `src/controllers/admin_waitlist.rs:112-115` | Legacy, delete |
| POST /api/v1/admin/waitlist/{registration_id}/reject | reject | `src/controllers/admin_waitlist.rs:116-119` | Legacy, delete |
| GET /api/v1/admin/events/{event_id}/capacity | show_capacity | `src/controllers/admin_events.rs:831-834`; handler `:636` | Legacy (API-85), delete |
| PATCH /api/v1/admin/events/{event_id}/capacity | adjust_capacity | `src/controllers/admin_events.rs:835-838`; handler `:610` | Legacy (API-84), delete |
| GET /api/v1/admin/events/{event_id}/extra-slots | list_extra_slots | `src/controllers/admin_events.rs:839-842`; handler `:672` | Legacy (API-87), delete |
| POST /api/v1/admin/events/{event_id}/extra-slots | grant_extra_slots | `src/controllers/admin_events.rs:843-846`; handler `:647` | Legacy (API-86), delete |
| POST /api/v1/admin/events/{event_id}/waitlist/promote-next | promote_next | `src/controllers/admin_events.rs:855-857`; handler `:591` | Legacy (API-68), delete |
| POST /api/v1/admin/extra-slots/{allocation_id}/revoke | revoke | `src/controllers/admin_extra_slots.rs:43-46` (whole controller) | Legacy (API-88), delete |
| GET /api/v1/admin/events/{event_id}/registrations | attendees | `src/controllers/admin_events.rs:847-850` | Stays; response carries waitlist and capacity fields |
| POST /api/v1/admin/registrations/{registration_id}/approve | approve | `src/controllers/admin_registrations.rs:153-166`; body `override_priority`, `override_reason` at `:64-66`, passed at `:130-131` | Stays (API-50); remove the two override fields (m8) |
| POST /api/v1/admin/registrations/{registration_id}/reject | reject | `src/controllers/admin_registrations.rs:153-166` | Stays (API-51) |
| GET /api/v1/me/registrations, GET .../{registration_id}, POST .../{registration_id}/cancel | index, show, cancel | `src/controllers/registrations.rs:166-169` | Stays; cancel logic changes (2.7) |
| POST /api/v1/events/{event_id}/speaker-submissions | create | `src/controllers/speaker_submissions.rs:440` | Stays; fallback request fields removed in Phase 2 |
| PATCH /api/v1/me/speaker-submissions/{id} | update | `src/controllers/speaker_submissions.rs:448` | Stays; fallback fields |
| Admin speaker submission routes (get, approve, reject, revoke, request-changes, schedule) | index, show, approve, reject, revoke, request_changes, update_schedule | `src/controllers/admin_speaker_submissions.rs:352-360`; fallback views built at `:123`, `:150` | Stays; fallback view removed in Phase 2 |
| Application-level HTTP fallback | api_fallback_routes | `src/app.rs:111`, `:221` | NOT legacy (JSON 404 for /api/*); exclude from cleanup |

Route wiring: `src/app.rs:95-98` (admin_events, admin_extra_slots, admin_registrations, admin_waitlist) and `src/app.rs:99-100` (events, registrations).

### 3.3 Services

Main legacy files chosen for this inventory (the plan names most of them; line counts from wc -l; total 5,976 lines, the figure used in section 2, row 20):

| File | Lines | Legacy content |
|---|---|---|
| src/services/waitlist.rs | 2223 | FIFO promotion, promote-next, reject from the waiting list, capacity adjustment |
| src/services/speaker_submissions/fallback.rs | 362 | Speaker fallback activation (activate_fallback), quotas, windows |
| src/models/event_extra_slot_allocations.rs | 697 | Targeted extra-slot model (see 3.4) |
| src/models/speaker_submission_fallbacks.rs | 383 | Fallback model and reconcile_waitlist (line 322) |
| src/models/attendee_approval_priority_audits.rs | 175 | Approval priority audit model |
| src/models/event_capacity_audits.rs | 229 | Capacity audit model |
| src/controllers/admin_waitlist.rs | 121 | Waitlist admin controller |
| src/controllers/admin_extra_slots.rs | 47 | Extra-slot revoke controller |
| src/tasks/reconcile_waitlist.rs | 152 | Task (see 3.7) |
| src/views/waitlist.rs | 132 | Waitlist views |
| src/views/extra_slots.rs | 103 | Extra-slot views |
| src/services/participation/cancel.rs | 321 | Cancel with auto-promotion and extra-slot release |
| src/services/participation/review.rs | 803 | Approve with priority, reject with auto-promotion |
| src/services/participation/apply.rs | 228 | Apply with EventFull and waitlist bypass guard |

Other services with pattern hits (counts are in 3.1): participation/queries.rs (73; QueueCategory, waitlist_position at lines 149-150 and 235-239); ops.rs (60; emit_stalled_pending_alerts at 649, settings at 655-711); admin_manual_emails.rs (55); email_notifications/recheck.rs (54); speaker_submissions/proposals.rs (54); events/queries.rs (51); events/lifecycle.rs (43; max_venue_capacity at 203, auto-FIFO at 317-318, cancel voids extra slots at 745-750); speaker_submissions/admin_review.rs (47); outbox/single_recipient.rs (29; type dispatch for waitlist, extra-slot and fallback types); outbox/mod.rs (22; insert_extra_slot_allocated at 236-238, insert_admin_stalled_pending_alert at 242-249); events/validation.rs (15; cancellation_deadline at 132-134; venue limit at 211-241); admin_users.rs (10; 455-574); identity.rs (8; deactivation promotion at 1591); speaker_submissions/mod.rs (4); icalendar.rs (4; test fixture at 244-248); outbox/published_fanout.rs (1; the 'waitlisted' literal at 291); participation/validation.rs (1).

### 3.4 Models and entities

| File | Hits | Note |
|---|---|---|
| src/models/event_participations.rs | 82 | Capacity source; ACTIVE_STATUSES at lines 24-30 (includes waitlisted and revision_requested) |
| src/models/events.rs | 69 | general_seats_remaining, capacity adjustment, auto-FIFO hooks |
| src/models/outbox_events.rs | 63 | Constants at 20-58 (WAITLIST_*, SPEAKER_FALLBACK_UNAVAILABLE, EXTRA_SLOT_ALLOCATED, ADMIN_STALLED_PENDING_ALERT); insert at 709 |
| src/models/email_notifications.rs | 55 | Constants at 14-29; enum at 34-48; ALL: [Self; 15] at 52; dedupe helpers at 119-174 |
| src/models/speaker_submission_fallbacks.rs | 53 | Whole model is legacy |
| src/models/attendee_applications.rs | 47 | reconcile_invariants at 283; duplicate queries at 316-320 and 355-356; reconcile_waitlist at 322; stalled_pending_stats_by_event_ids at 484 (keep) |
| src/models/event_extra_slot_allocations.rs | 18 | Whole model is legacy |
| src/models/attendee_approval_priority_audits.rs | 18 | Whole model is legacy |
| src/models/admin_audit_logs.rs | 14 | AuditAction::WaitlistPromoted (lines 83, 96, 110, 143); AuditPayload::WaitlistPromoted (177, 244, 444) |
| src/models/event_capacity_audits.rs | 12 | Whole model is legacy (not named in the plan's Phase 2 delete list) |
| src/models/event_registrations.rs | 0 (facade) | 6-line re-export of event_participations, declared at src/models/mod.rs:15; not in the plan |
| src/models/_entities/attendee_applications.rs | 13 | Generated |
| src/models/_entities/events.rs | 10 | Generated |
| src/models/_entities/event_participations.rs | 7 | Generated |
| src/models/_entities/event_capacity_audits.rs | 5 | Generated; delete in Phase 2 |
| src/models/_entities/speaker_submissions.rs | 4 | Generated |
| src/models/_entities/speaker_submission_fallbacks.rs | 1 | Generated; delete in Phase 2 |
| src/models/_entities/event_extra_slot_allocations.rs | 1 | Generated; delete in Phase 2 |
| src/models/_entities/attendee_approval_priority_audits.rs | 1 | Generated; delete in Phase 2 |
| src/models/_entities/event_registrations.rs | n/a | Orphan: table_name "event_registrations" at line 7; not declared in src/models/_entities/mod.rs; the table no longer exists after m20261301 renamed it (migration line 34). Not in the plan |
| src/models/_entities/prelude.rs, mod.rs, users.rs | 4, 4, 2 | Generated; re-exports and pattern hits |

### 3.5 Tables, columns, indexes and CHECK constraints (from migrations)

"Plan" column: what section 5 of the plan does with the object. Phase 1 means changed in the Phase 1 migration; Phase 2 means dropped in the Phase 2 migration.

| Object | Kind | Location | Plan |
|---|---|---|---|
| event_participations.status value waitlisted | CHECK ck_event_participations_status | m20261701_000001_waitlist_and_speaker_fallback.rs:23-24; current version m20261119:29-33 | Phase 1 removes from active set; Phase 2 drops from CHECK |
| ix_event_participations_waitlist_fifo | index | m20261701:38-39 | Phase 2 drop |
| attendee_applications.source_type (direct, speaker_fallback) | column and CHECK | m20261701:43-44, :52 | Phase 1 adds admin_added (T-02); Phase 2 drops speaker_fallback |
| attendee_applications.source_speaker_submission_id | column, FK to speaker_submissions ON DELETE RESTRICT | m20261701:45 | Phase 2 drop (see B1 for the wipe order) |
| attendee_applications.waitlisted_at, promoted_at, promoted_by, promotion_override_reason | columns | m20261701:46-48 | Phase 2 drop |
| ck_attendee_applications_source_pair, _promotion_pair, _promoted_by, _override_reason | CHECK | m20261701:53-63 | Phase 2 drop (source_pair is updated in Phase 1, T-02) |
| uq_attendee_applications_source_submission | unique index | m20261701:68-69 | Phase 2 drop |
| attendee_applications.promotion_mode, original_waitlist_position, approval_priority_overridden, approval_override_reason, approval_skipped_head_participation_id, approval_priority_rank_at_decision | columns | m20261901:95-101 | Phase 2 drop |
| ck_aa_promotion_mode, ck_aa_approval_override_consistency, ck_aa_approval_rank_positive | CHECK | m20261901:111-126 | Phase 2 drop |
| event_participations.capacity_source | column | m20261901:59-60 | Kept in Phase 1 (T-01), Phase 2 drop |
| ck_event_participations_capacity_source | CHECK | m20261901:76-87 | Phase 1 rewrite (T-01); Phase 2 drop |
| ix_ep_event_pending_priority | index | m20261901:90-92 | Phase 2 drop |
| events.venue_capacity_limit (nullable today) | column | m20261901:23 | Phase 1 NOT NULL (section 2.1) |
| events.general_registered_count, extra_registered_count, allocated_extra_count | columns | m20261901:24-26 | general kept in Phase 1; extra and allocated Phase 2 drop |
| ck_events_general_registered_range | CHECK | m20261901:34-35 | Phase 1 drop (T-01) |
| ck_events_extra_registered_nonneg, ck_events_allocated_extra_nonneg, ck_events_registered_count_total | CHECK | m20261901:36-41 | Phase 2 drop (the plan does not name them) |
| ck_events_venue_capacity_limit | CHECK | m20261901:42-49 | Phase 1 replace (T-01) |
| events.registered_count range check ck_events_registered_count_range | CHECK | created m20261220:45; dropped m20261901:56 | Already gone |
| events.cancellation_deadline, ck_events_deadlines | column and CHECK | m20261220:30, :49-51; re-created m20261301:23-29 | Phase 2 drop of the column |
| events.max_speakers, approved_speaker_count | columns | m20261301:17-22 | Keep max_speakers (BR-13); keep the count |
| ck_events_approved_speaker_count_range | CHECK | m20261301:31-32 | Phase 1 drop (T-01) |
| event_capacity_audits (table, CHECKs, index) | table | m20261901:133-168 | Phase 2 drop |
| attendee_approval_priority_audits (table, CHECKs, index) | table | m20261901:171-199 | Phase 2 drop |
| event_extra_slot_allocations (table, CHECKs, 2 partial unique indexes, 1 index) | table | m20261901:202-256 | Phase 2 drop |
| speaker_submission_fallbacks (table, CHECKs, indexes) | table | m20261701:73-113 | Phase 2 drop |
| ck_outbox_events_type (current list includes waitlist.joined, waitlist.promoted, speaker_fallback.unavailable, extra_slot.allocated, admin.stalled_pending_alert) | CHECK | m20261119:46-70 (runs last); earlier m20261902:21-36 | Keep historical values in Phase 2; the new Phase 1 rewrite must restate the full list (M2) |
| ck_outbox_events_fanout_bound (includes admin.stalled_pending_alert) | CHECK | m20261902:42-50 | Extend if the new admin type needs a bounded fan-out (m7) |
| ck_email_notifications_type (includes waitlist_joined, waitlist_promoted, speaker_fallback_unavailable, extra_slot_allocated, admin_stalled_pending_alert) | CHECK | m20261119:69-90 (runs last); earlier m20261902:56-68 | Keep historical values |
| ck_admin_audit_logs_action (contains waitlist.promoted) and ck_admin_audit_logs_action_target_pair | CHECK | m20261117_000001_add_admin_audit_logs.rs:25-37 and :41-46 | Keep (T-03) |
| uq_event_participations_active (includes waitlisted) | unique index | m20261119:40-43 | Phase 1 replace (section 2.2) |
| ix_event_participations_pending_queue | index | m20261401:49-51 | Phase 2 drop (not named in the plan) |
| uq_event_registrations_event_user | dropped constraint | m20261301:59 | Already gone (errors.rs:1096 still maps it) |

### 3.6 Settings keys and config/*.yaml keys

- WaitlistSettings (src/settings/participation.rs:79-99): max_batch_promote (50), override_reason_max_length (500), max_over_capacity_pending_per_event (50), max_outstanding_pending_per_event (200), pending_review_threshold_hours (48, KEEP), stalled_alert_cooldown_hours (24, KEEP), max_venue_capacity (100000, KEEP), max_batch_extra_slots (50, DELETE), reconcile_batch_size (100, DELETE). Helper methods effective_venue_limit and effective_pending_cap are in participation.rs after line 110 (legacy).
- Wiring: src/settings/mod.rs:46 (field waitlist), :148 (loaded), :216-218 (tests); src/mailers/auth.rs:163 (waitlist: Default::default() in a test value).
- RegistrationSettings (src/settings/participation.rs:19): reason_min_length, reason_max_length, review_note_max_length, max_applications_per_event (KEEP; the plan's cap of 5 uses this key).
- Each config file has the same settings.waitlist block (keys above) and a settings.registration block:
  - config/development.yaml: waitlist at 187-196; max_applications_per_event at 186.
  - config/production.yaml: waitlist at 225-234; max_applications_per_event at 224.
  - config/test.yaml: waitlist at 118-127; max_applications_per_event at 117.
  - config/test_queue.yaml: waitlist at 116-125; max_applications_per_event at 115.
- Scheduler entries (section 3.7) exist only in config/development.yaml and config/production.yaml.
- Not legacy, do not delete: the fallback: keys in config/development.yaml:25, production.yaml:66-67 and test.yaml:19 are Loco HTTP fallback middleware.

### 3.7 Scheduler jobs and tasks

| Name | Kind | Location | Legacy? |
|---|---|---|---|
| reconcile_waitlist | scheduler, "0 */5 * * * * *", output silent | config/development.yaml:123-126; config/production.yaml:163-166; task src/tasks/reconcile_waitlist.rs (152 lines); registered src/app.rs:153; module src/tasks/mod.rs:17 | Yes. The stalled-pending alert moves to its own task before deletion (plan section 5) |
| check_registration_counters | task, registered, not scheduled | src/app.rs:157; invariants at src/tasks/check_registration_counters.rs:47; waitlist block at :70 | Partly: the waitlist block at :70 |
| ops_report | task, registered, not scheduled; calls the alert emitter | src/app.rs:165; src/tasks/ops_report.rs:34-35 | Keep; change the alert caller |
| enqueue_event_reminders | scheduler, "run every 5 minutes" | config/development.yaml:99-101; config/production.yaml:139-141; task src/tasks/enqueue_event_reminders.rs; registered src/app.rs:152 | Not legacy. Pattern for the new finalize reminder task (outbox insert with dedupe key) |
| event_banner_cleanup | task, registered, not scheduled (no scheduler entry found in config) | src/app.rs:164 | Not legacy |
| backfill_event_tickets | task, registered, not scheduled (run by deploy/release.sh:275) | src/app.rs:151 | Not legacy |
| create_admin | task (grants admin role to an existing user; no insert) | src/app.rs:155; src/tasks/create_admin.rs:12-27 | Not legacy |
| complete_past_events, outbox_sweep, auth_email_sweep, email_notification_sweep, submission_file_cleanup, avatar_cleanup (and avatar_inventory_sweep), purge_history | scheduler entries | config/development.yaml:96-130 range; config/production.yaml:136-166 range | Not legacy |

All tasks are registered in src/app.rs:150-166 (fn register_tasks). Tasks are also declared in src/tasks/mod.rs (14 pub mod lines). Worker classes on the queue: OutboxDispatchWorker (src/workers/outbox_dispatch.rs:138) and SendEmailNotificationWorker (src/workers/send_email_notification.rs:80). The loco-rs default class name is the UpperCamelCase type name (loco-rs-1.3.1/src/bgworker/mod.rs:933-939); no override was found in src (grep fn class_name). Queue row names are therefore expected to be those names (not verified at run time).

### 3.8 Outbox and e-mail notification types, mailer code and templates

- Outbox event type constants (src/models/outbox_events.rs:20-58): legacy WAITLIST_JOINED (:26), WAITLIST_PROMOTED (:28), SPEAKER_FALLBACK_UNAVAILABLE (:30), EXTRA_SLOT_ALLOCATED (:46), ADMIN_STALLED_PENDING_ALERT (:48), AGGREGATE_SPEAKER_SUBMISSION_FALLBACK (:54), AGGREGATE_EXTRA_SLOT_ALLOCATION (:58). Dedupe helpers at :119-190; insert at :709.
- E-mail notification type enum (src/models/email_notifications.rs:34-48), constants (:14-29), ALL: [Self; 15] (:52). Legacy variants: WaitlistJoined, WaitlistPromoted, SpeakerFallbackUnavailable, ExtraSlotAllocated, AdminStalledPendingAlert.
- Dispatcher (src/workers/outbox_dispatch.rs): type list at :113; ADMIN_STALLED_PENDING_ALERT arm at :180-190 (uses app_settings.waitlist.pending_review_threshold_hours at :184); WAITLIST_JOINED, WAITLIST_PROMOTED, SPEAKER_FALLBACK_UNAVAILABLE and EXTRA_SLOT_ALLOCATED routed to dispatch_attendee_application at :191-200.
- Single-recipient dispatch: src/services/outbox/single_recipient.rs:6-15 (imports), :90-92 (WAITLIST_JOINED branch).
- Mailer statics (src/mailers/event_notifications.rs): waitlist_joined :35, waitlist_promoted :37, speaker_fallback_unavailable :39, extra_slot_allocated :57, admin_stalled_pending_alert :59. Builders: build_waitlist_joined :424, build_waitlist_promoted :448, build_speaker_fallback_unavailable :471, build_extra_slot_allocated :737, build_admin_stalled_pending_alert :761. The attendee_application_received builder (:372) renders a speaker-fallback branch: src/mailers/event_notifications/attendee_application_received/html.t:6 and text.t:5 ({% if fallback_source %}).
- Template directories under src/mailers/event_notifications/ (each with html.t, text.t, subject.t). Legacy: waitlist_joined/, waitlist_promoted/, speaker_fallback_unavailable/, extra_slot_allocated/. The admin_stalled_pending_alert/ directory is replaced by the new admin type (plan 2.6). attendee_application_received/ contains the legacy fallback branch.
- Admin manual e-mail: src/services/admin_manual_emails.rs:480-495 (match arm builds the alert mail), :1264 (manual send refused), :1715-1723 (parse of the dedupe key).
- Recheck: src/services/email_notifications/recheck.rs:101 (legacy types return None), :801-845 (AdminStalledPendingAlert branch).
- Frontend type union of notification types: frontend/src/types/api.ts:773-776 and :784.

### 3.9 Frontend pages, components, lib and types/api.ts

Named legacy items (hand-checked):
- Route: /admin/waitlist renders AdminWaitlistPage at frontend/src/App.tsx:190-193 (imports at :27). Page file: frontend/src/pages/admin/AdminWaitlistPage.tsx (114 pattern hits; over-capacity prompt state at :39-43, :89; executePromoteNext at :333-376 handles over_capacity_confirmation_required at :357-364).
- Other pages with legacy hits (counts in the table below): AdminRegistrationsQueuePage.tsx, AdminRegistrationDetailPage.tsx, AdminEventDetailPage.tsx, AdminEventFormPage.tsx, AdminEventsPage.tsx, AdminHealthPage.tsx (waitlist and stalled counters), AdminAuditLogsPage.tsx, public/EventDetailPage.tsx, public/EventsDiscoveryPage.tsx, me/MySubmissionDetailPage.tsx, me/MyParticipationsPage.tsx, me/ApplyToSpeakPage.tsx.
- Components: components/submissions/FallbackStatus.tsx (whole component is legacy), components/submissions/SubmissionForm.tsx (fallback fields), components/events/EventParticipationSidebar.tsx, components/events/RegistrationApplicationModal.tsx, components/events/CancelParticipationModal.tsx, components/participations/RegistrationsTab.tsx, components/participations/SubmissionsTab.tsx, components/participations/CancelRegistrationModal.tsx, components/admin/AdminEventHeaderStats.tsx, components/admin/AdminEventAttendeesTab.tsx, components/admin/ManualEmailModal.tsx, components/admin/UserVerificationSection.tsx, components/feedback/EventFeedbackPanel.tsx.
- Error mapping: frontend/src/lib/errors.ts. ERROR_MESSAGES entries: waitlist codes at :30-32 (already_waitlisted, registration_not_waitlisted, waitlist_fifo_violation); fallback at :33 and :203; capacity_below_registrations at :44; approval_priority_violation at :147-148; over_capacity_confirmation_required at :149-150; pending_backlog_limit_reached at :151-152; capacity_exceeds_venue_limit at :153; extra_slot_* at :155-159. Special-case formatters: over_capacity_confirmation_required at :380-389; capacity_exceeds_venue_limit at :402; capacity_below_registrations at :415; extra_slot_not_revocable at :422. Generic API error class in frontend/src/lib/api.ts (ApiError).
- Types: frontend/src/types/api.ts. Legacy exported names and lines: RegistrationStatus (includes 'waitlisted') :296; ApplicationSourceType (speaker_fallback) :298; CapacitySource :300; QueueCategory :304; QueueCategoryFilter :306; PromotionMode :308; ExtraSlotStatus :315; ExtraSlotStatusFilter :325; AdminRegistrationExtraSlotBrief :472; FallbackIntentStatus :599; AttendeeFallbackView :607; WaitlistItemView :845; AdminWaitlistItemView :873; AdminWaitlistQueryParams :875; PromoteNextParams :887; PromoteNextResult :893; AdjustCapacityParams :902; CapacityAuditSource :908; EventCapacityAuditView :910; AdminEventCapacityView :924; EventCapacityBreakdownView :953; ExtraSlotBeneficiaryView :955; ExtraSlotAllocationView :963; GrantExtraSlotsParams :985; GrantExtraSlotsResult :993; RevokeExtraSlotParams :1003. Legacy fields: RegistrationWindowView.waitlist_available :179; ViewerParticipationView waitlist_position :191, has_targeted_extra_slot :192; EventViewerView can_join_waitlist :199; EventSummaryView cancellation_deadline :230; AdminEventCapacitySummaryFields :251-262 (venue_capacity_limit, general_registered_count, extra_registered_count, allocated_extra_count, stalled_pending_count, waitlisted_count); RegistrationApplicationView waitlisted_at :339, promoted_at :340, promotion_mode :341, waitlist_position :355, capacity_source :356, has_targeted_extra_slot :357; AdminRegistrationView capacity_source :490, is_stalled :497, extra_slot :498; ApproveRegistrationParams override_priority :511; AdminRegistrationsQueryParams stalled :527, stalled_only :528; AttendeeFallbackView usage :596, :692; SubmissionPayload attendee_fallback_requested :840 and attendee_fallback_reason :841 (declared at :832); EventMutationPayload venue_capacity_limit :822 and cancellation_deadline :825 (declared at :809); AdminWaitlistQueryParams sort :881; PromoteNextParams confirm_over_capacity :889.
- Plan's "types/api.ts entries" are the same set: the names above are the Phase 2 delete candidates.
- Frontend tests: frontend/src/components/__tests__/WaitlistFairnessAndExtraSlots.test.tsx (215 hits; over_capacity at :116 and :1005-1060) and WaitlistAndFallback.test.tsx (54 hits), plus the per-file counts in the table below.

Generated table: frontend/src files with at least one hit for the frontend pattern (waitlist, fallback, extra slot/extraSlot, approval priority, capacity_source, cancellation_deadline, general/extra_registered, allocated_extra, promot, reconcile_waitlist, QueueCategory, waitlist_available, can_join_waitlist, waitlist_position, over_capacity, waitlisted, stalled; case-insensitive):

| File | Hits |
|---|---|
| `frontend/src/App.tsx` | 3 |
| `frontend/src/components/__tests__/AdminAttendanceInsights.test.tsx` | 15 |
| `frontend/src/components/__tests__/AdminCheckIn.test.tsx` | 1 |
| `frontend/src/components/__tests__/AdminEventRosterCsv.test.tsx` | 8 |
| `frontend/src/components/__tests__/AdminNotificationsPage.test.tsx` | 9 |
| `frontend/src/components/__tests__/AdminOpsAndAudit.test.tsx` | 14 |
| `frontend/src/components/__tests__/AdminQueueSearch.test.tsx` | 6 |
| `frontend/src/components/__tests__/AdminUsersV15.test.tsx` | 1 |
| `frontend/src/components/__tests__/AgendaAndSlideSharing.test.tsx` | 2 |
| `frontend/src/components/__tests__/AttendeeApplicationFlow.test.tsx` | 1 |
| `frontend/src/components/__tests__/CalendarIcsExport.test.tsx` | 5 |
| `frontend/src/components/__tests__/CloneEventModal.test.tsx` | 7 |
| `frontend/src/components/__tests__/DateTimePresentation.test.tsx` | 3 |
| `frontend/src/components/__tests__/EventAndAdminFlows.test.tsx` | 1 |
| `frontend/src/components/__tests__/EventBannerManager.test.tsx` | 1 |
| `frontend/src/components/__tests__/EventsCalendar.test.tsx` | 1 |
| `frontend/src/components/__tests__/EventsDiscoveryCalendar.test.tsx` | 1 |
| `frontend/src/components/__tests__/ManualEmailModal.test.tsx` | 3 |
| `frontend/src/components/__tests__/PostEventFeedback.test.tsx` | 5 |
| `frontend/src/components/__tests__/QrScannerPanel.test.tsx` | 1 |
| `frontend/src/components/__tests__/RoleAndSubmissionFlow.test.tsx` | 2 |
| `frontend/src/components/__tests__/SafeMarkdown.test.tsx` | 2 |
| `frontend/src/components/__tests__/SpeakerRevocationAndRevision.test.tsx` | 2 |
| `frontend/src/components/__tests__/WaitlistAndFallback.test.tsx` | 54 |
| `frontend/src/components/__tests__/WaitlistFairnessAndExtraSlots.test.tsx` | 219 |
| `frontend/src/components/account/avatarFileValidation.ts` | 1 |
| `frontend/src/components/admin/AdminEventAttendeesTab.tsx` | 6 |
| `frontend/src/components/admin/AdminEventHeaderStats.tsx` | 13 |
| `frontend/src/components/admin/ManualEmailModal.tsx` | 27 |
| `frontend/src/components/admin/UserVerificationSection.tsx` | 5 |
| `frontend/src/components/events/CancelParticipationModal.tsx` | 7 |
| `frontend/src/components/events/EventParticipationSidebar.tsx` | 27 |
| `frontend/src/components/events/RegistrationApplicationModal.tsx` | 7 |
| `frontend/src/components/feedback/EventFeedbackPanel.tsx` | 1 |
| `frontend/src/components/layout/AppShell.tsx` | 1 |
| `frontend/src/components/participations/CancelRegistrationModal.tsx` | 4 |
| `frontend/src/components/participations/RegistrationsTab.tsx` | 24 |
| `frontend/src/components/participations/SubmissionsTab.tsx` | 6 |
| `frontend/src/components/submissions/FallbackStatus.tsx` | 26 |
| `frontend/src/components/submissions/SubmissionForm.tsx` | 33 |
| `frontend/src/components/ui/UserAvatar.tsx` | 1 |
| `frontend/src/lib/__tests__/accountVerification.test.ts` | 1 |
| `frontend/src/lib/__tests__/calendarIcs.test.ts` | 1 |
| `frontend/src/lib/__tests__/eventCalendarApi.test.ts` | 1 |
| `frontend/src/lib/__tests__/safeMarkdown.test.ts` | 1 |
| `frontend/src/lib/api.ts` | 2 |
| `frontend/src/lib/avatarCache.ts` | 2 |
| `frontend/src/lib/errors.ts` | 22 |
| `frontend/src/lib/eventCalendar.ts` | 2 |
| `frontend/src/lib/format.ts` | 36 |
| `frontend/src/pages/admin/AdminAuditLogsPage.tsx` | 4 |
| `frontend/src/pages/admin/AdminEventDetailPage.test.tsx` | 8 |
| `frontend/src/pages/admin/AdminEventDetailPage.tsx` | 7 |
| `frontend/src/pages/admin/AdminEventFormPage.tsx` | 19 |
| `frontend/src/pages/admin/AdminEventsPage.tsx` | 11 |
| `frontend/src/pages/admin/AdminHealthPage.tsx` | 23 |
| `frontend/src/pages/admin/AdminRegistrationDetailPage.tsx` | 52 |
| `frontend/src/pages/admin/AdminRegistrationsQueuePage.tsx` | 41 |
| `frontend/src/pages/admin/AdminSubmissionDetailPage.tsx` | 4 |
| `frontend/src/pages/admin/AdminWaitlistPage.tsx` | 111 |
| `frontend/src/pages/me/ApplyToSpeakPage.tsx` | 1 |
| `frontend/src/pages/me/MyParticipationsPage.test.tsx` | 1 |
| `frontend/src/pages/me/MyParticipationsPage.tsx` | 2 |
| `frontend/src/pages/me/MySubmissionDetailPage.tsx` | 5 |
| `frontend/src/pages/public/EventDetailPage.test.tsx` | 11 |
| `frontend/src/pages/public/EventDetailPage.tsx` | 25 |
| `frontend/src/pages/public/EventsDiscoveryPage.tsx` | 1 |
| `frontend/src/styles/global.css` | 2 |
| `frontend/src/types/api.ts` | 99 |

Distinct frontend files: 69; total hits: 1051.

### 3.10 Tests (tests/ and tests_e2e/, pattern S without api_fallback)

Legacy-model suites named by the plan are: tests/migration/tc_mig*.rs, tests/queue/db_roles.rs, tests/workers/*waitlist* and *extra_slot*, tests/tasks/reconcile_waitlist.rs, tests_e2e/tier4_real_world/scenarios.rs. Suites that test the new behaviour (tests/requests/curated_registration.rs, independent_speaker.rs, tests/services/curated_concurrency.rs) do not exist yet (NOT VERIFIED: they are planned).

| File | Hits |
|---|---|
| `tests/migration/tc_mig.rs` | 27 |
| `tests/migration/tc_mig_v110.rs` | 37 |
| `tests/migration/tc_mig_v17.rs` | 132 |
| `tests/migration/tc_mig_v18_notifications.rs` | 6 |
| `tests/models/attendance_insights.rs` | 4 |
| `tests/models/attendee_applications.rs` | 6 |
| `tests/models/event_check_ins.rs` | 5 |
| `tests/models/event_registrations.rs` | 9 |
| `tests/models/event_tickets.rs` | 4 |
| `tests/models/events.rs` | 23 |
| `tests/models/mod.rs` | 1 |
| `tests/models/notifications.rs` | 6 |
| `tests/models/speaker_submission_fallbacks.rs` | 33 |
| `tests/queue/db_roles.rs` | 3 |
| `tests/requests/admin_capacity_and_extra_slots.rs` | 64 |
| `tests/requests/admin_manual_emails.rs` | 1 |
| `tests/requests/admin_notifications.rs` | 4 |
| `tests/requests/admin_registrations.rs` | 16 |
| `tests/requests/admin_user_attendance.rs` | 5 |
| `tests/requests/admin_users.rs` | 11 |
| `tests/requests/auth.rs` | 5 |
| `tests/requests/email_change_and_deactivation.rs` | 25 |
| `tests/requests/email_ownership.rs` | 3 |
| `tests/requests/event_calendar_ics.rs` | 2 |
| `tests/requests/event_cloning.rs` | 8 |
| `tests/requests/events_read.rs` | 5 |
| `tests/requests/events_write.rs` | 26 |
| `tests/requests/lifecycle_emails.rs` | 27 |
| `tests/requests/mod.rs` | 4 |
| `tests/requests/past_events_v110.rs` | 40 |
| `tests/requests/program_agenda_and_slides.rs` | 2 |
| `tests/requests/registrations_read.rs` | 9 |
| `tests/requests/registrations_write.rs` | 10 |
| `tests/requests/roster_and_speaker_lifecycle.rs` | 13 |
| `tests/requests/speaker_fallback.rs` | 83 |
| `tests/requests/submission_files.rs` | 2 |
| `tests/requests/tickets.rs` | 1 |
| `tests/requests/v17_kit.rs` | 6 |
| `tests/requests/vietnamese_search.rs` | 7 |
| `tests/requests/waitlist.rs` | 121 |
| `tests/requests/waitlist_fairness.rs` | 92 |
| `tests/services/check_in_concurrency.rs` | 2 |
| `tests/services/event_concurrency.rs` | 2 |
| `tests/services/extra_slots_and_priority_concurrency.rs` | 35 |
| `tests/services/feedback_concurrency.rs` | 2 |
| `tests/services/mod.rs` | 4 |
| `tests/services/registration_concurrency.rs` | 10 |
| `tests/services/role_concurrency.rs` | 2 |
| `tests/services/speaker_fallback_service.rs` | 108 |
| `tests/services/waitlist_concurrency.rs` | 52 |
| `tests/services/waitlist_service.rs` | 246 |
| `tests/support/mod.rs` | 5 |
| `tests/tasks/backfill_event_tickets.rs` | 3 |
| `tests/tasks/check_registration_counters.rs` | 10 |
| `tests/tasks/mod.rs` | 1 |
| `tests/tasks/reconcile_waitlist.rs` | 27 |
| `tests/workers/event_reminder_notifications.rs` | 1 |
| `tests/workers/extra_slot_and_stalled_notifications.rs` | 21 |
| `tests/workers/lifecycle_notifications.rs` | 3 |
| `tests/workers/mod.rs` | 2 |
| `tests/workers/outbox.rs` | 2 |
| `tests/workers/waitlist_notifications.rs` | 162 |
| `tests_e2e/common/mod.rs` | 4 |
| `tests_e2e/tier1_features/f15_to_f19_storage.rs` | 1 |
| `tests_e2e/tier1_features/f20_to_f23_api_frontend.rs` | 4 |
| `tests_e2e/tier2_boundaries/b08_to_b14_domain_auth.rs` | 5 |
| `tests_e2e/tier2_boundaries/b20_to_b23_api_frontend.rs` | 5 |
| `tests_e2e/tier3_combinations/pairwise_interactions.rs` | 1 |
| `tests_e2e/tier4_real_world/scenarios.rs` | 17 |

Distinct test files: 69; total hits: 1625. Test binary: tests/mod.rs (auto-discovered) and the [[test]] e2e target at Cargo.toml:68-70.

### 3.11 Migrations, deploy, runbooks, docs and agent files (pattern S)

| File | Hits |
|---|---|
| `config/development.yaml` | 7 |
| `config/production.yaml` | 7 |
| `config/test.yaml` | 5 |
| `config/test_queue.yaml` | 3 |
| `deploy/.env.prod.example` | 1 |
| `deploy/backup.sh` | 1 |
| `deploy/loadtest/seed.sql` | 7 |
| `deploy/monitoring/queries.sql` | 37 |
| `deploy/postgres/harden.sql` | 8 |
| `deploy/rehearsals/rehearse_v51_live_compose_maintenance.sh` | 1 |
| `deploy/restore.sh` | 1 |
| `deploy/smoke.sh` | 3 |
| `docs/runbooks/db-restore.md` | 3 |
| `docs/runbooks/failed-emails.md` | 11 |
| `docs/runbooks/go-live-checklist.md` | 3 |
| `docs/runbooks/release.md` | 2 |
| `docs/runbooks/stuck-outbox.md` | 1 |
| `docs/runbooks/ticket-check-in.md` | 9 |
| `migration/src/lib.rs` | 8 |
| `migration/src/m20261117_000001_add_admin_audit_logs.rs` | 2 |
| `migration/src/m20261119_000001_speaker_revocation_and_revision_controls.rs` | 20 |
| `migration/src/m20261220_000001_events.rs` | 2 |
| `migration/src/m20261301_000001_event_participations.rs` | 2 |
| `migration/src/m20261701_000001_waitlist_and_speaker_fallback.rs` | 45 |
| `migration/src/m20261702_000001_waitlist_fallback_notification_types.rs` | 7 |
| `migration/src/m20261801_000001_speaker_and_event_lifecycle_notifications.rs` | 12 |
| `migration/src/m20261803_000001_event_reminder_notifications.rs` | 12 |
| `migration/src/m20261901_000001_unified_capacity_priority_and_extra_slots.rs` | 96 |
| `migration/src/m20261902_000001_extra_slot_and_stalled_alert_notifications.rs` | 16 |

Other documentation and agent files (counts only, not reviewed line by line): docs/SYSTEM_DESIGN.md, docs/SYSTEM_DESIGN_v1.3_REVIEW.md, docs/IMPLEMENTATION_BACKLOG_v1.3.md, docs/security-review.md, docs/UI_DESIGN, docs/superpowers/ (46 files), docs/improvements/ (2 files, the plan and business notes), .agents/ (226 files, including .agents/skills and .agents/tasks), .claude/skills/ (3 files), .agents/HANDOFF.md.

Runbooks named by the plan (section 5 Documentation) all exist: docs/runbooks/release.md, go-live-checklist.md, db-restore.md, stuck-outbox.md, failed-emails.md, ticket-check-in.md. docs/SYSTEM_DESIGN.md is the design source that still documents API-65..69, API-84..88 and the waitlist model (grep hits in that file are design text, not code).
### 3.12 Pattern false positives (hits that are NOT Phase 2 legacy)

- api_fallback_routes: src/app.rs:111, :221; config fallback: keys (development.yaml:25, production.yaml:66-67, test.yaml:19); src/settings/production_guard.rs:148-316 (HTTP fallback middleware).
- "promot" matches file-slide promotion: src/services/submission_files/upload.rs:465, :515, :575-589.
- "fallback" as a local or generic word: src/services/admin_audit_logs.rs:328-334; src/services/tokens.rs:31; src/tasks/create_admin.rs:5 (comment).
- Test-only default: src/mailers/auth.rs:163.
- Keep-list items that match the pattern but stay: pending_review_threshold_hours, stalled_alert_cooldown_hours, max_venue_capacity, stalled_pending_stats_by_event_ids, admin.stalled_pending_alert handling (until replaced by the plan), max_applications_per_event.

### 3.13 Totals

- Distinct files matching pattern S (waitlist, fallback, extra slot and the other legacy identifiers listed in 3.1, including the false positives in 3.12): 249 across src, migration, tests, tests_e2e, frontend/src, config, deploy, docs/runbooks; 257 when the frontend-specific pattern is added; 531 across the whole repo excluding target, node_modules, .git and dist (includes docs, .agents and .claude).
- Frontend-only files with the frontend pattern: 69.
- Rust source files (src) with pattern S: 83 (table 3.1).
- Migration files with pattern S: 10 plus lib.rs (table 3.11).
- Test files (tests and tests_e2e) with pattern S: see table 3.10.
- The plan's figure of 182 files is not reproduced (section 2, row 20).

## 4. Wipe table list check (plan section 2.10)

### 4.1 Every table in the database (from migrations) and its wipe status

25 application tables are created or renamed by migrations. Each is marked as kept or deleted under the plan's section 2.10 lists. Result: no table is UNLISTED.

| # | Table | Created or renamed by | Plan 2.10 status |
|---|---|---|---|
| 1 | users | m20220101_000001_users (lib.rs:45); extended by m20261201 | KEPT |
| 2 | admin_audit_logs | m20261117_000001_add_admin_audit_logs.rs:15 | KEPT |
| 3 | event_tickets | m20261117_150421_add_event_tickets_and_check_ins.rs:19 | DELETED |
| 4 | event_check_ins | m20261117_150421:31 | DELETED |
| 5 | event_banners | m20261118_000001_add_event_banners.rs:29 | DELETED |
| 6 | speaker_applications | m20261215_000001_speakers.rs:15 | KEPT |
| 7 | speaker_profiles | m20261215_000001_speakers.rs:45 | KEPT |
| 8 | events | m20261220_000001_events.rs:15 | DELETED |
| 9 | event_participations | created as event_registrations (m20261225_000001_event_registrations.rs:15), renamed in m20261301_000001_event_participations.rs:34 | DELETED |
| 10 | notification_preferences | m20261230_000001_notifications.rs:16 | KEPT |
| 11 | outbox_events | m20261230:30 | DELETED |
| 12 | email_notifications | m20261230:65 | DELETED |
| 13 | speaker_submissions | m20261301:71 | DELETED |
| 14 | speaker_submission_files | m20261304_000001_speaker_submission_files.rs:15 | DELETED |
| 15 | attendee_applications | m20261401_000001_attendee_applications.rs:26 | DELETED |
| 16 | account_verification_audits | m20261501_000001_account_verification_and_ownership.rs:80 | KEPT |
| 17 | user_avatars | m20261502_000001_user_avatars.rs:19 | KEPT |
| 18 | email_ownership_policies | m20261601_000001_email_ownership_policies.rs:24 | KEPT |
| 19 | email_ownership_policy_audits | m20261601:36 | KEPT |
| 20 | speaker_submission_fallbacks | m20261701_000001_waitlist_and_speaker_fallback.rs:73 | DELETED |
| 21 | event_feedbacks | m20261805_000001_add_post_event_feedback.rs:19 | DELETED |
| 22 | speaker_session_feedbacks | m20261805:41 | DELETED |
| 23 | event_capacity_audits | m20261901_000001_unified_capacity_priority_and_extra_slots.rs:133 | DELETED |
| 24 | attendee_approval_priority_audits | m20261901:171 | DELETED |
| 25 | event_extra_slot_allocations | m20261901:202 | DELETED |

Outside migrations: seaql_migrations (SeaORM bookkeeping, kept by the plan) and pg_loco_queue (loco-rs queue, see 4.4).

The plan's deleted set has 16 tables and its kept set has 9 application tables plus seaql_migrations. 16 + 9 = 25, so the two lists cover every table.

### 4.2 Foreign keys into events, event_participations, users and attendee_applications

Each line gives the parent, then each referencing table with its location and its wipe status (D = deleted, K = kept).

- events (parent): event_check_ins (m20261117_150421:35, RESTRICT) D; event_banners (m20261118_000001:32, SET NULL) D; email_notifications (m20261230:70, RESTRICT) D; event_participations (m20261225:18) D; event_feedbacks (m20261805:22) D; speaker_session_feedbacks (m20261805:44) D; event_capacity_audits (m20261901:136, SET NULL) D; attendee_approval_priority_audits (m20261901:174) D; event_extra_slot_allocations (m20261901:205) D.
- event_participations (parent): event_tickets (m20261117_150421:23) D; speaker_submissions (composite FK, m20261301:93) D; attendee_applications (composite FK m20261401:43; approval_skipped_head_participation_id at m20261901:100, SET NULL) D; speaker_submission_fallbacks (activated_participation_id, m20261701:80) D; event_feedbacks (m20261805:23) D; speaker_session_feedbacks (m20261805:46) D; attendee_approval_priority_audits (m20261901:175 and :182) D; event_extra_slot_allocations (m20261901:206) D.
- users (parent): admin_audit_logs (m20261117_000001:18) K; notification_preferences (m20261230:18, CASCADE) K; speaker_applications (m20261215:18 and :25) K; speaker_profiles (m20261215:47) K; user_avatars (m20261502:22) K; account_verification_audits (m20261501:83 and :85) K; email_ownership_policies (m20261601:28) K; email_ownership_policy_audits (m20261601:39) K; users self-reference (m20261201_000001_extend_users.rs:34, SET NULL) K. Deleted-side references: events (m20261220:31-32), event_tickets and event_check_ins (m20261117_150421:36-37), event_banners (m20261118:34), event_participations (m20261225:19), email_notifications (m20261230:69), speaker_submissions (m20261301:83), speaker_submission_files (m20261304:19), attendee_applications (m20261401:33 and m20261701:48), event_feedbacks (m20261805:24), speaker_session_feedbacks (m20261805:47), event_capacity_audits (m20261901:138), attendee_approval_priority_audits (m20261901:177, :183, :186), event_extra_slot_allocations (m20261901:208, :210, :215).
- attendee_applications (parent): attendee_approval_priority_audits (m20261901:176) D; event_extra_slot_allocations (m20261901:207) D.

Other parents used for the ordering check in 4.3:
- speaker_submissions: speaker_submission_files (m20261304:18) D; speaker_submission_fallbacks (m20261701:76) D; attendee_applications (m20261701:45, source_speaker_submission_id, ON DELETE RESTRICT) D; speaker_session_feedbacks (m20261805:45) D.
- speaker_applications: speaker_profiles (m20261215:52, SET NULL) K.
- outbox_events: email_notifications (m20261230:71, SET NULL) D.

Result: no table outside the plan's two lists references events, event_participations, users or attendee_applications. Kept tables reference only users and speaker_applications. The ordering problem is in 4.3.

### 4.3 Wipe order check against the plan's listed order (section 2.10)

Plan order (plan line 204): event_check_ins, event_tickets, speaker_session_feedbacks, event_feedbacks, speaker_submission_files, speaker_submission_fallbacks, speaker_submissions, attendee_approval_priority_audits, event_extra_slot_allocations, event_capacity_audits, attendee_applications, event_participations, event_banners, email_notifications, outbox_events, events.

- Violation: attendee_applications is deleted after speaker_submissions, but attendee_applications.source_speaker_submission_id references speaker_submissions with ON DELETE RESTRICT (m20261701:45). The DELETE on speaker_submissions fails while any attendee application still references it. The App::truncate order (src/app.rs:169-197) gets this right: attendee_applications is truncated before speaker_submissions. See B1.
- All other child-before-parent pairs in the plan's order are satisfied (checked against 4.2).

### 4.4 Loco job-queue rows and the wipe

- Table: pg_loco_queue (loco-rs-1.3.1/src/bgworker/pg.rs:55, :76, :288-308). It lives in schema loco_queue, owned by app_queue, whose search_path is loco_queue (deploy/postgres/roles.sql:35-37).
- app_owner (which runs migrations) has USAGE on schema loco_queue and SELECT on its tables only (roles.sql:41-43). It has no DELETE. All three roles are NOSUPERUSER (roles.sql:16-18).
- Consequence: the plan's step "the Loco job-queue rows for the outbox and e-mail workers are cleared as well" cannot run inside the app_owner migration as written. See B2.
- Row names to clear: OutboxDispatchWorker and SendEmailNotificationWorker (section 3.7), identified in pg_loco_queue.name and task_data.
- Cold deploy: the queue table is created at first boot, not by migrate (deploy/release.sh:241-242), so the wipe must tolerate its absence (cf. src/services/ops.rs:238, to_regclass check).

### 4.5 Plan 2.10 guards and verification (for completeness)

- EVENT_DATA_WIPE_CONFIRM: not present in the repo (new, expected).
- Migrations run as app_owner: deploy/release.sh:143 and :238 (compose run migrate). Whether the migrate service uses app_owner credentials is NOT VERIFIED (deploy/docker-compose.prod.yml was not read).
- The post-wipe verification list (2.10) can be implemented against the table list in 4.1 and the FK list in 4.2.

## 5. Other facts the plan asks Task 0 to establish

### 5.1 Admin fan-out e-mail (fan_out_admin_stalled_alert_batch_in_tx)

How it works today:
1. Enqueue: insert_admin_stalled_pending_alert (src/models/outbox_events.rs:709-735) writes one outbox_events row, type admin.stalled_pending_alert, dedupe key admin.stalled_pending_alert:{event_id}:{cooldown_bucket} (:187-190), fanout_upper_bound = max(users.id) (:720-721), payload with event_pid and cooldown_bucket. Callers: src/services/ops.rs:722 (inside the emitter at :649) and the wrapper src/services/outbox/mod.rs:242-249.
2. Dispatch: src/workers/outbox_dispatch.rs:180-188 claims the row and calls outbox::fan_out_admin_stalled_alert with pending_review_threshold_hours.
3. Fan-out: src/services/outbox/published_fanout.rs:452-572 runs one keyset batch per transaction. It renews the lease, skips unless the event is published and not started (:475-478), checks for at least one stalled pending application (:481-491), selects active verified admins (role admin, status active, email_verified_at not null, optional email-ownership check) with id > cursor and id <= fanout_upper_bound (:499-511), inserts one email_notifications row per admin with dedupe key admin.stalled_pending_alert:{event}:{bucket}:{user} (:512-523), and advances fanout_cursor and recipients_created (the cursor UPDATE that follows the insert; exact lines NOT VERIFIED). Batches are enqueued after commit by enqueue_emails (:191-203). The loop is fan_out_admin_stalled_alert (:607-640).
4. Render: src/services/email_notifications/recheck.rs:351-354 (published-only rule) and :801-845 (stalled branch: admin role check, not-started check, stalled count re-read, then build_admin_stalled_pending_alert).
5. Build: src/mailers/event_notifications.rs:59-60 (template directory), :274-283 (AdminStalledPendingAlertMail), :761-800 (builder).
6. Manual send refusal: src/services/admin_manual_emails.rs:1264 and :1715-1723.

Files that must change for a new admin-alert type (the plan's finalize reminder):
- Migration: CHECK lists ck_outbox_events_type, ck_outbox_events_fanout_bound (if the type needs a bounded fan-out) and ck_email_notifications_type. Restate the full lists (M2).
- src/models/outbox_events.rs: constant near :48, dedupe helper near :187-190, insert helper near :709.
- src/models/email_notifications.rs: TYPE_ constant near :29, enum variant near :48, ALL array length at :52 (15 to 16), as_str and from_str arms, dedupe helpers near :488-505.
- src/services/outbox/mod.rs (wrapper near :242) and src/services/outbox/single_recipient.rs (imports and match arms near :6-15 and :90).
- src/workers/outbox_dispatch.rs: imports near :15-19, type list near :113, dispatch arm near :180-190.
- src/services/outbox/published_fanout.rs: a new fan-out function, or a generic variant of :452-572 and :607-640.
- src/services/email_notifications/recheck.rs: the None arm near :101 and a new branch near :801-845.
- src/services/admin_manual_emails.rs: build arm near :480-495, refusal arm near :1264, parse arm near :1715-1723.
- src/mailers/event_notifications.rs: static directory near :59-60, mail struct near :274, builder near :761, test near :1576-1590; and the templates src/mailers/event_notifications/<new>/{html,text,subject}.t.
- Enqueue task: a new task file and its scheduler entry (section 5.2).

### 5.2 Scheduler jobs: what it takes to add one task

Evidence: src/app.rs:150-166 (register_tasks), src/tasks/mod.rs (pub mod list), config/development.yaml:93-127 and config/production.yaml:133-166 (scheduler jobs). The test configs have no scheduler section.
1. Create src/tasks/<name>.rs with a struct that implements the loco_rs Task trait: fn task() returns TaskInfo{name, detail}, and async fn run(&self, app_context, vars) does the work. Pattern: src/tasks/enqueue_event_reminders.rs (dedupe through an outbox insert, then enqueue_after_commit).
2. Add pub mod <name>; to src/tasks/mod.rs.
3. Add tasks.register(tasks::<name>::<Struct>); inside register_tasks (src/app.rs:150-166).
4. Add an entry under scheduler.jobs in config/development.yaml and config/production.yaml: a key, run: "<task name>" (arguments are allowed, for example "avatar_cleanup mode:inventory"), schedule: "run every N minutes" or a 7-field cron such as "0 */5 * * * * *", and optionally output: silent.
5. No new worker is needed: the task only inserts outbox rows (the plan says zero new workers).

### 5.3 Frontend error code mapping and over_capacity_confirmation_required

- Mapping file: frontend/src/lib/errors.ts (ERROR_MESSAGES at :4). The plan's guess is correct. The ApiError class is in frontend/src/lib/api.ts.
- Message entry: over_capacity_confirmation_required at errors.ts:149-150.
- Formatter reading err.errors: errors.ts:380-389 (candidate_promote_count, open_general_review_slots, over_capacity_count).
- Backend emitter: src/errors.rs:195-199 (variant), :456 (code string), :614 (status), :952-962 (payload fields). Raised only by src/services/waitlist.rs:1340-1344, when n > open_slots and confirm_over_capacity is false.
- Accepting flag: confirm_over_capacity in the promote-next body (src/controllers/admin_events.rs:585 and :602); frontend/src/types/api.ts:889.
- UI: frontend/src/pages/admin/AdminWaitlistPage.tsx:39-43 (prompt state), :89, :333-348 (repeat with confirm_over_capacity true), :357-364 (opens the prompt on the 409), :955-982 (dialog).
- Tests: frontend/src/components/__tests__/WaitlistFairnessAndExtraSlots.test.tsx:116 and :1005-1060.
- Plan T-14 replaces it with confirmation_required. The new mapping entry is needed, and the old entry goes away in Phase 2.

### 5.4 PATCH /api/v1/me and the user row creation sites

- Route: src/controllers/me.rs:317 (.add("/me", patch(update))). Handler: src/controllers/me.rs:138-151. Body: src/controllers/me.rs:39-49 (UpdateMeParams has only name, with a validator length rule using NAME_MIN_LENGTH and NAME_MAX_LENGTH and the single_line_opt deserializer).
- Validators: the validator::Validate derive (me.rs:17-19 imports), and the ValidJson extractor from src/extractors/valid_json.rs (imported at me.rs:19-21). Service: src/services/identity.rs:788-800 (update_profile). Response: UserView with avatar (me.rs:145-150).
- Signup: src/services/identity.rs:256 (register) and :267-282 (register_in_tx builds users::ActiveModel with explicit fields and ..Default::default()); route src/controllers/auth.rs:72.
- Seed fixtures: src/fixtures/users.yaml (2 users), loaded by src/app.rs:211 (db::seed).
- create_admin: no insert; it grants the role to an existing user (src/tasks/create_admin.rs:12-27).
- Test helpers: tests/support/mod.rs:26 (create_user), :50 (create_manual_verified_user), :73 (create_legacy_verified_user), :187 (create_with_role), :198 (create_admin).
- Raw SQL: 30 occurrences of INSERT INTO users in 16 files under tests/ and tests_e2e/ (plus one fixture file, tests/migration/fixtures/fx_v12.sql:6). Examples: tests/models/users.rs:12 (INSERT_PREFIX), tests/services/db_errors.rs:26 and :41, tests/services/registration_concurrency.rs:264, tests/services/waitlist_service.rs:100, tests/tasks/backfill_event_tickets.rs:109, tests/workers/outbox.rs:163 and :679, tests_e2e/tier1_features/f01_to_f07_db_schema.rs:720, tests_e2e/tier2_boundaries/b01_to_b07_db_schema.rs:1348-1458. Most use explicit column lists, so nullable profile columns do not break them. Every statement was not checked (NOT VERIFIED for all 30).
- Migrations: users created by m20220101_000001_users (lib.rs:45), extended by m20261201_000001_extend_users.rs.
- Speaker profile columns (read-only at runtime): src/models/_entities/speaker_profiles.rs:13-18.

### 5.5 Speaker rejection e-mail and review_note

- The speaker reviewed mail struct has no review_note field (src/mailers/event_notifications.rs:173-185). The speaker_submission_reviewed/ template directory has no review_note (grep). The mailer test asserts that the rejection body does not contain review_note (src/mailers/event_notifications.rs:1372-1373). So the rejection e-mail does NOT include review_note today. The plan's 2.8 change is required.

### 5.6 Stalled-pending alert: emitter and settings

- Emitter: src/services/ops.rs:649 (emit_stalled_pending_alerts, plural). Callers: src/tasks/reconcile_waitlist.rs:138 and src/tasks/ops_report.rs:34-35 (the plan says only reconcile_waitlist; see section 2, row 15).
- Settings read by the emitter: settings.waitlist.pending_review_threshold_seconds() (src/services/ops.rs:654), stalled_alert_cooldown_hours (:655), reconcile_batch_size (:656), pending_review_threshold_hours (:711). The fan-out gets pending_review_threshold_hours from src/workers/outbox_dispatch.rs:184.
- Bucketing: outbox_events::stalled_alert_cooldown_bucket(now, cooldown_hours) (src/services/ops.rs:657-658) gives the dedupe bucket.
- Eligible events: status published and starts_at > now() (SQL in src/services/ops.rs around :666-668); live check at :705-707.

## 6. Discrepancies and risks

Severity: blocker = the plan cannot be executed as written; major = wrong or missing scope that changes a task; minor = small wording or completeness gap.

### 6.1 Blockers

- B1 (blocker). Wipe order, plan 2.10 (implementation-plan.md:204). speaker_submissions is listed before attendee_applications, but attendee_applications.source_speaker_submission_id references speaker_submissions with ON DELETE RESTRICT (migration/src/m20261701_000001_waitlist_and_speaker_fallback.rs:45). The DELETE on speaker_submissions fails whenever a speaker-fallback application exists. Fix: list attendee_applications before speaker_submissions. App::truncate already does this (src/app.rs:169-197).
- B2 (blocker). Queue cleanup inside the app_owner migration, plan 2.10 (implementation-plan.md:204). pg_loco_queue lives in schema loco_queue owned by app_queue. app_owner has only USAGE and SELECT there (deploy/postgres/roles.sql:41-43) and is NOSUPERUSER (roles.sql:16). The DELETE of queue rows would fail with permission denied. Fix: run the queue cleanup as app_queue in a separate, documented step (or add an explicit reviewed grant), and make the workers tolerate a missing row. Also guard for a queue table that does not exist on a cold deploy (deploy/release.sh:241-242).

### 6.2 Major

- M1. Alert emitter callers, plan 1.1 row 15 and section 5 (Task 8). emit_stalled_pending_alerts is also called from src/tasks/ops_report.rs:34-35, not only from reconcile_waitlist (src/tasks/reconcile_waitlist.rs:138). Fix: name both callers in 1.1 and in Task 8, and state where ops_report gets the alert after reconcile_waitlist is removed.
- M2. Outbox and e-mail CHECK lists, plan 1.1 row 11, T-03 and Task 1. The effective lists come from m20261119_000001_speaker_revocation_and_revision_controls.rs, which is registered last (lib.rs:77). m20261902_000001 (registered at lib.rs:71, and the chronologically latest file) drops speaker_submission.revoked, speaker_submission.revision_requested and the matching e-mail types (m20261902:21-36 and :56-68), and m20261119 restores them. The plan does not say so. Fix: the Phase 1 migration must restate the complete outbox and e-mail lists (existing 15 + 15 values, the revoke and revision types, and the new admin type). Note the dependency on registration order in the plan.
- M3. Section 5 file map is incomplete for the legacy inventory (section 3). Missing: src/authz/policies.rs (44 hits: can_join_waitlist :130, can_manage_waitlist :136, can_promote_waitlist_entry :142, can_reject_waitlist_entry :148); src/services/outbox/single_recipient.rs (29); src/services/outbox/mod.rs (22); src/workers/outbox_dispatch.rs (:180-200); src/views/admin.rs (:352-356, waitlist and fallback counters in the ops view); src/views/speaker_submissions.rs (33); src/controllers/speaker_submissions.rs (32); src/controllers/admin_speaker_submissions.rs (21); src/models/event_capacity_audits.rs (12; not in the Phase 2 delete list); src/models/event_registrations.rs (facade); src/models/_entities/* (generated; includes the orphan event_registrations.rs); src/models/admin_audit_logs.rs (AuditPayload::WaitlistPromoted); src/settings/mod.rs and src/settings/participation.rs; src/services/icalendar.rs (test fixture); the attendee_application_received fallback branch; and the frontend components in 3.9. Fix: add these rows to section 5, or make Task 10 gate on the section 3 inventory with zero matches left.
- M4. Profile column collision, plan T-10 and 2.9. The plan defines users.linkedin_url as an https link of max 300 characters, and the other plan (docs/superpowers/plans/2026-11-18-reusable-speaker-profiles-and-portfolio.md:77, :93-95) defines it as VARCHAR(512) with an https CHECK. That plan also adds headline, github_url and website_url (:9) and changes UpdateMeParams (:28), which the curated plan also changes. Fix: pick one definition now, before Task 2, and list every shared column.
- M5. Capacity source on cancelled rows, plan 1.1 row 2 and T-01 (plan line 104). The current CHECK allows cancelled attendee rows to keep 'general' or 'targeted_extra' (m20261901:83). T-01 says all attendee statuses other than registered take NULL. The plan does not say whether cancel clears capacity_source; the cancel path was not verified (NOT VERIFIED). Fix: state the Phase 1 CHECK for cancelled rows and the cancel behaviour.

### 6.3 Minor

- m1. Plan 1.1 row 15: scheduler entries are not in all config files (test.yaml and test_queue.yaml have no scheduler key). Fix the wording.
- m2. Plan 1.1 row 14: ops.rs has no duplicate query; the duplicate checks are in attendee_applications.rs:316-356, restore.sh:211-282 and monitoring/queries.sql:170-217. Fix the wording.
- m3. Plan 1.1 row 2: ck_events_approved_speaker_count_range also requires approved_speaker_count >= 0 (m20261301:31-32). Also ck_events_registered_count_range is already dropped (m20261901:56).
- m4. CONSTRAINT_ERRORS holds dead entries and their tests: uq_event_registrations_event_user (src/errors.rs:1096; constraint dropped at m20261301:59) and ck_events_registered_count_range (src/errors.rs:1135; dropped at m20261901:56); tests at src/errors.rs:2095, :2101, :2137-2138. Fix: remove them in Phase 1 and update the tests.
- m5. CONSTRAINT_ERRORS has no entries for the other CHECKs the plan changes: ck_outbox_events_type, ck_email_notifications_type, ck_admin_audit_logs_action, ck_admin_audit_logs_action_target_pair, ck_attendee_applications_source_pair (grep of src/errors.rs). A new CHECK failure will surface as a generic error. Fix: add mappings or state that these stay unmapped.
- m6. Audit target types, T-03. ck_admin_audit_logs_action_target_pair (m20261117_000001:41-46) allows only user, event, registration and policy targets. The plan does not say which target type each new action uses (event.finalized, attendee.manually_added, attendee.revoked). Fix: add the pairs.
- m7. Fan-out bound for the new admin type. ck_outbox_events_fanout_bound (m20261902:42-50) lists the existing admin alert, and the insert sets fanout_upper_bound = max(users.id) (src/models/outbox_events.rs:720-721). The plan does not say whether the new type joins that check. Fix: state it in Task 4.
- m8. API-50 override fields. src/controllers/admin_registrations.rs:64-66 and :130-131 (override_priority, override_reason) and frontend/src/types/api.ts:511 are not in the plan's API-50 contract. Fix: list their removal in section 3.
- m9. Plan 1.1 row 12 says the app cannot delete most event-domain tables. Not revoked: events, event_tickets, event_check_ins, outbox_events, email_notifications (harden.sql:3-5 says the app purges some of them). Fix the wording.
- m10. Plan 1.1 row 20 and section 1.1 "about 5,200 lines": see section 2, row 20 (182 files and 5,200 lines not reproduced).
- m11. Orphan generated entity src/models/_entities/event_registrations.rs (table_name "event_registrations", :7) is not declared in _entities/mod.rs and not in the plan. Fix: delete in Phase 2.

### 6.4 Items not verified in this task

- Baseline test runs (plan Task 0 step 4: cargo test --workspace and npm test) were not run, because this task forbids cargo, npm and builds. NOT VERIFIED: current pass or fail state of the suites.
- Whether the migrate service and the harden step run with app_owner credentials in production compose (deploy/docker-compose.prod.yml was not read). NOT VERIFIED.
- Runtime behaviour of Loco queue class names and of the queue rows (section 3.7). NOT VERIFIED.
- Whether any cancelled attendee row keeps capacity_source at runtime (M5). NOT VERIFIED.
- Whether the 30 raw INSERT INTO users statements in tests all use explicit column lists (section 5.4). NOT VERIFIED for every statement.
- Plan line numbers were taken from the plan file as read on this checkout (368 lines). Plan statements not cited here (for example the Vietnamese UX text in section 4) were not checked.

## 7. Summary of the most important findings

1. Plan section 2.10 cannot run as written: the wipe deletes speaker_submissions before attendee_applications, which references it with ON DELETE RESTRICT (B1).
2. Plan section 2.10 clears Loco queue rows from the app_owner migration, but pg_loco_queue belongs to app_queue and app_owner has no DELETE on it (B2).
3. The effective outbox and e-mail CHECK lists come from the migration registered last (m20261119), not the file with the latest name (m20261902). A Phase 1 rewrite must restate the revoke and revision types (M2).
4. The alert emitter has two callers (reconcile_waitlist and ops_report), not one (M1).
5. Section 1.1 is mostly confirmed (CHECK names, unique index, error mapping, grants, owner views, legacy callers). Corrections: admin_approve locks the event and the speaker row (not only the speaker row); the scheduler is absent from the test configs; the duplicate-active query is not in ops.rs.
6. Legacy inventory: 249 distinct files in code, tests, frontend, config, deploy and runbooks under the main pattern (257 with the frontend pattern, 531 repo-wide); the plan's 182 figure is not reproduced. Section 3.1 and 3.9-3.11 list every file.
7. Wipe table list: all 25 application tables are classified; none is unlisted; no kept table references a deleted table; the Loco queue table is pg_loco_queue (schema loco_queue).
8. The plan's Phase 2 file map omits about 15 legacy-touching files, including src/authz/policies.rs (44 hits) and the outbox dispatcher (M3).
9. Profile columns collide with docs/superpowers/plans/2026-11-18-reusable-speaker-profiles-and-portfolio.md on linkedin_url, and that plan adds three more user columns (M4).
10. The speaker rejection e-mail does not include review_note, and the mailer test asserts that (section 5.5); the attendee rejection text promises details in the app (section 2, row 18).
