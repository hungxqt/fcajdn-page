# Admin Manual Email Dispatch and Template Test Console Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `install.ps1`, or `docs/superpowers/plans/2026-11-17-ticket-check-in.md` during planning.

**Goal:** Enable Admins to manually preview, test-send (`[THỬ NGHIỆM]`), and operationally dispatch or re-send **all 14 email types** in the platform (3 authentication emails + 11 event/participation notification emails), enforcing strict real-database state preconditions on operational sends while providing a zero-side-effect template preview & test-send mode.

**Architecture:** Zero database schema migration is required—reuse the existing `users` auth-token generation columns (`AuthEmailWorker`), `outbox_events` (`OutboxDispatchWorker`), `email_notifications` (`SendEmailNotificationWorker`), `AuthMailer`, `EventNotificationMailer`, and `RateLimiter`. Expose four `RequireAdmin` endpoints (`API-98..101`) under `/api/v1/admin`:
1. **Safe Preview (`API-98`) & `[THỬ NGHIỆM]` Test Send (`API-99`):** Render any of the 14 Tera templates with variant selectors (`approved`/`rejected`, `fallback_source`, `location_type`, optional event context without `online_url`) using non-functional placeholder tokens and deliver `[THỬ NGHIỆM]`-prefixed test emails under Admin rate limits without touching `users`, `outbox_events`, or `email_notifications`.
2. **State-Validated Operational Dispatch (`API-100`) & Row Resend (`API-101`):** Synchronously verify that the target `users` / `events` / `event_participations` / `attendee_applications` / `speaker_submissions` / `speaker_submission_fallbacks` rows match the exact DB state and `v1.6` email ownership policy required by that email type, then either enqueue `AuthEmailWorker` (never exposing raw CSPRNG tokens), upsert/re-arm the canonical `email_notifications` row (minting a fresh `Message-ID` when re-sending a `sent` row so Gmail/Exchange does not deduplicate/drop it), or re-arm an `outbox_events` fan-out.

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17, Tera 2, React 19, TypeScript, Vite, Vitest and Testing Library. Zero new Rust crates, zero new npm packages, zero schema migrations.

**Spec:** User requirement (2026-11-18) + Finding 14 in `docs/superpowers/2026-11-17-feature-recommendations.md` and sections 1–6 below. Baseline references: `src/mailers/{auth,event_notifications}.rs`, `src/services/{auth_email,identity,outbox,email_notifications,admin_notifications}.rs`, `config/production.yaml` (CSP `style-src 'self'`), `AGENTS.md`, and `.claude/skills/loco/SKILL.md`. All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **“Use the batteries.”** Add zero crates and zero npm packages. Reuse `RequireAdmin`, `ValidJson`, `AuthMailer`, `EventNotificationMailer`, `AuthEmailWorker`, `OutboxDispatchWorker`, `SendEmailNotificationWorker`, `RateLimiter`, and `AppSettings`.
- **“Fat model, slim controller.”** Keep `email_notifications` / `outbox_events` reset SQL and `dedupe_key` constructors on `src/models/{email_notifications,outbox_events}.rs`, orchestration and precondition checks in `src/services/admin_manual_emails.rs`, and thin HTTP handlers in `src/controllers/admin_notifications.rs`.
- **Hard security & domain invariants (CRITICAL):**
  1. **Zero raw auth token exposure (`SEC-01`):** Operational auth dispatches (`verification`, `password_reset`, `email_ownership`) **never** mint or return raw tokens in HTTP responses or logs; they only increment the user's generation counter under `users FOR UPDATE` and enqueue `AuthEmailWorker`. Test sends (`API-99`) use the constant literal `"TEST-PREVIEW-TOKEN-DO-NOT-USE"`.
  2. **Zero `online_url` in emails (`ADR-022` / design §10.6):** Neither preview (`API-98`), test send (`API-99`), nor operational dispatch (`API-100`) ever includes `events.online_url`.
  3. **Strict DB-state enforcement on operational sends:** Operational dispatch (`API-100`) and row resend (`API-101`) **never** allow sending a template that contradicts live DB state (e.g., cannot send `"approved"` to a `pending` or `rejected` applicant; `decision` is derived strictly from the live DB row, never from untrusted request parameters). Ineligible targets fail synchronously with `409 Conflict` (`code` + Vietnamese message) rather than silently queueing a row that immediately turns `skipped`.
  4. **Respect `v1.6` email ownership & marketing opt-in:** Operational event emails check `email_ownership_policies::load_effective_policy` (`409 email_ownership_unproven` when required and unproven), operational `password_reset` checks `require_email_ownership_for_password_reset`, and operational `event_published` strictly requires `notification_preferences.email_enabled = true` (`409 recipient_opted_out` — marketing unsubscribe is never bypassed).
  5. **Anti-open-relay guard on `[THỬ NGHIỆM]` test sends (`API-99`):** Controlled by `settings.admin_manual_email.test_allow_any_recipient` (`false` in `config/production.yaml`, `true` in `development.yaml`/`test.yaml`). When `false`, `to_email` (defaulting to the calling Admin's email) must belong to an active `admin` user in `users` (`403 test_recipient_restricted` otherwise), preventing a compromised session from spamming arbitrary external addresses.
  6. **Fresh `Message-ID` on `sent` row resends:** `src/services/email_notifications.rs:978` preserves `claimed.message_id` across retries so SMTP timeouts deduplicate at the provider. When an Admin **intentionally** resends a row whose prior `status == 'sent'`, `API-100`/`API-101` mints a fresh `message_id = format!("<en-{}-m{}@{}>", row.pid, Uuid::new_v4().simple(), settings.mail.domain)` while resetting `status = 'pending'`, ensuring Gmail/Workspace/Exchange delivers the new copy to the inbox instead of silently dropping it as a duplicate `Message-ID`.
  7. **CSP compliance (`style-src 'self'`):** In-browser preview (`ManualEmailModal.tsx`) renders **Subject**, **Plain Text (`text.t`)**, and **HTML Source (`html.t`)** in safe `<pre>`/`<code>` blocks—never `dangerouslySetInnerHTML` or inline-styled `srcDoc` iframes that would violate `config/production.yaml`'s `style-src 'self'`.
- Future verification commands before completion: `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-18. Recheck before implementation.

| Existing file | Relevant current behavior |
|---|---|
| `src/mailers/auth.rs` & `src/workers/auth_email.rs` | Renders and delivers **3** `AuthEmailKind` types: `verification`, `password_reset`, `email_ownership`. |
| `src/services/auth_email.rs` (lines 138–152) & `src/services/identity.rs` (line 1124) | `AuthEmailKind::EmailOwnership` requires `user.email_ownership_request_tv == Some(user.token_version)` both at token issuance and at `confirm_email_ownership` (`API-59`). |
| `src/models/email_notifications.rs` (lines 28–56) & `src/mailers/event_notifications.rs` | Defines and renders all **11** `EmailNotificationType` variants (`event_published`, `event_cancelled`, `event_schedule_changed`, `event_reminder_24h`, `attendee_application_received`, `attendee_application_reviewed`, `waitlist_joined`, `waitlist_promoted`, `speaker_fallback_unavailable`, `speaker_submission_received`, `speaker_submission_reviewed`). |
| `src/services/email_notifications.rs` (lines 510–994, 1317–1348) | `recheck_and_render` validates live state and renders from `dedupe_key` (`outbox_event_id` is nullable via `LEFT JOIN`); `admin_retry` (`API-48`) only allows `WHERE status = 'failed'`. |
| `src/services/outbox.rs` (lines 248, 1052) | `event.published` keys `fanout_upper_bound` on `users.id` (`max(users.id)`), whereas `event.cancelled`, `event.schedule_changed`, and `event.reminder_24h` key `fanout_upper_bound` on `event_participations.id` (`max(event_participations.id)`). |
| `src/views/notifications.rs` (lines 120–152) & `frontend/src/types/api.ts` | `AdminEmailView` masks `recipient_email`, omits `skipped_reason`, and `frontend/src/types/api.ts` has minor field drift (`event`, `last_error_code`, `failed_at`) relative to `src/views/notifications.rs`. |
| `frontend/src/pages/admin/AdminNotificationsPage.tsx` | Lists `email_notifications` (`status=all` + `notification_type` filter) and only offers `"Gửi lại"` on `status === 'failed'`. |

### Complete Catalogue of All 14 Supported Email Types

| # | Family | `email_type` key | Operational Target & Required Live DB Preconditions (`API-100`) |
|---|---|---|---|
| 1 | Auth | `verification` | `user_id`: `users.status = 'active'` AND `email_verified_at IS NULL` (+ resend cooldown). |
| 2 | Auth | `password_reset` | `user_id`: `users.status = 'active'`, `email_verified_at IS NOT NULL`, and proven `email_ownership_verified_at` when `require_email_ownership_for_password_reset = true` (+ cooldown). |
| 3 | Auth | `email_ownership` | `user_id`: `users.status = 'active'`, `email_verified_at IS NOT NULL`, `email_ownership_verified_at IS NULL`; binds `email_ownership_request_tv = Some(user.token_version)` (+ cooldown). |
| 4 | Event | `event_published` | `event_id` (`status = 'published'`) + either `scope = 'single_user'` (`user_id` with `notification_preferences.email_enabled = true`) or `scope = 'event_audience'` (re-arms outbox fan-out for opted-in users not yet notified). |
| 5 | Event | `event_cancelled` | `event_id` (`status = 'cancelled'`) + `single_user` (participant in `registered`/`approved`/`pending`/`waitlisted`) or `event_audience`. |
| 6 | Event | `event_schedule_changed` | `event_id` (`status = 'published'`, `starts_at > now()`) + `single_user` (`attendee/registered` or `speaker/approved`, bound to current `event.schedule_revision`) or `event_audience`. |
| 7 | Event | `event_reminder_24h` | `event_id` (`status = 'published'`, `starts_at > now()`) + `single_user` (`attendee/registered` or `speaker/approved`) or `event_audience` (allows organizers to send reminders manually even outside the 24h cron window!). |
| 8 | Attendee | `attendee_application_received` | `event_id` (`published`) + `user_id`: active `attendee` participation in `status = 'pending'` with `promoted_at IS NULL`. |
| 9 | Attendee | `attendee_application_reviewed` | `event_id` (`published`) + `user_id`: `attendee` participation in `status = 'registered'` (`Approved`) or latest `'rejected'` (`Rejected`) — decision derived strictly from DB! |
| 10 | Waitlist | `waitlist_joined` | `event_id` (`published`) + `user_id`: active `attendee` participation in `status = 'waitlisted'`. |
| 11 | Waitlist | `waitlist_promoted` | `event_id` (`published`) + `user_id`: active `attendee` participation in `status = 'pending'` with `attendee_applications.promoted_at IS NOT NULL`. |
| 12 | Fallback | `speaker_fallback_unavailable` | `event_id` + `user_id` (or `submission_id`): `speaker_submission_fallbacks` row with `intent_status = 'unavailable'` and `outcome_reason IS NOT NULL`. |
| 13 | Speaker | `speaker_submission_received` | `event_id` (`published`) + `user_id` (or `submission_id`): `speaker` participation in `status = 'pending'`. |
| 14 | Speaker | `speaker_submission_reviewed` | `event_id` (`published`) + `user_id` (or `submission_id`): `speaker` participation in `status = 'approved'` (`Approved`) or `'rejected'` (`Rejected`) — decision derived strictly from DB! |

*(Extensibility note: When Wave 2 Plan 8 `email_change` or Plan 10 `speaker_submission_revoked` / `revision_requested` are implemented later, their enum arms plug directly into `ManualEmailType`.)*

### Proposed product defaults (for user review)

1. **API numbering (`API-98..101`):** Following `API-01..83` (implemented in workspace + check-in `70..72` + Wave 1 `73..83`) and `API-84..97` (Wave 2 Plans 6–13), this plan proposes **`API-98..101`**. Recheck the live API registry before implementation.
2. **Zero schema migration:** Reuses `users`, `outbox_events`, and `email_notifications` with all existing `CHECK` constraints intact (`ck_email_notifications_lease`, `ck_email_notifications_fields`, `ck_outbox_events_fanout_bound`).
3. **Production test-email recipient guard (`test_allow_any_recipient: false` in prod):** Test emails (`API-99`) default to the signed-in Admin's own email (and in production only allow active Admin addresses unless `test_allow_any_recipient: true` is explicitly configured), preventing external spam abuse while giving full Mailpit flexibility in dev/test.
4. **Per-Admin test-send rate limit:** Max `10` `[THỬ NGHIỆM]` test sends per `600` seconds per Admin (`429 too_many_requests` with `Retry-After`), plus shared global SMTP `RateLimiter` permit acquisition.

---

## 2. Backend domain & SQL contracts

### 2.1. Settings (`src/settings.rs` & `config/{development,test,production}.yaml`)

Add `AdminManualEmailSettings` to `AppSettings` (boot-validated):
```yaml
admin_manual_email:
  enabled: true
  # false in production.yaml (only active Admin emails allowed as test recipients); true in dev/test
  test_allow_any_recipient: false
  test_max_per_window: 10
  test_window_seconds: 600
```

### 2.2. Canonical `email_notifications` upsert / reset SQL (`src/models/email_notifications.rs`)

When operational dispatch (`API-100` single-user) or row resend (`API-101`) targets a canonical `dedupe_key`:
- Lock/inspect existing row by `dedupe_key` (or `pid` for `API-101`) inside `begin_locking_tx`:
  - If `status IN ('pending', 'sending')`: abort with `409 email_already_in_flight` (`"Email này đang nằm trong hàng đợi hoặc đang được gửi."`).
  - If `status IN ('failed', 'skipped', 'sent')`:
    - Compute `next_message_id`: if prior `status == "sent"`, mint `Some(format!("<en-{}-m{}@{}>", row.pid, Uuid::new_v4().simple(), mail_domain))`; else keep `row.message_id`.
    - Execute atomic reset satisfying `ck_email_notifications_lease` and `ck_email_notifications_fields`:
      ```sql
      UPDATE email_notifications
         SET recipient_email = $2::varchar,
             status = 'pending',
             attempts = 0,
             available_at = now(),
             queued_at = now(),
             lease_token = NULL,
             lease_expires_at = NULL,
             send_started_at = CASE WHEN status = 'sent' THEN NULL ELSE send_started_at END,
             sent_at = NULL,
             failed_at = NULL,
             skipped_reason = NULL,
             last_error_code = NULL,
             last_error = NULL,
             message_id = $3::varchar,
             updated_at = now()
       WHERE id = $1::bigint
         AND status IN ('failed', 'skipped', 'sent')
      RETURNING *
      ```
  - If no row exists yet (`API-100`): `INSERT INTO email_notifications` with `outbox_event_id = NULL`, `status = 'pending'`, `available_at = now()`, `queued_at = now()`.
- Commit transaction, then call `services::email_notifications::enqueue(ctx, row.id).await` (if queue enqueue transiently fails, `queued_at = now()` ensures `email_notification_sweep` recovers it automatically).

### 2.3. Event-wide audience fan-out SQL (`API-100` with `scope = "event_audience"`)

For the 4 event-level types (`event_published`, `event_cancelled`, `event_schedule_changed`, `event_reminder_24h`):
- Compute exact `fanout_upper_bound` matching `src/services/outbox.rs`:
  - `event.published`: `(SELECT COALESCE(max(id), 0) FROM users)`
  - `event.cancelled`, `event.schedule_changed`, `event.reminder_24h`: `(SELECT COALESCE(max(id), 0) FROM event_participations WHERE event_id = $1)`
- Upsert `outbox_events` on canonical `dedupe_key` (`event.published:<id>`, `event.cancelled:<id>`, `event.schedule_changed:<id>:<schedule_revision>`, `event.reminder_24h:<id>`):
  - If `status == 'processing'` or `status == 'pending'`: return `409 outbox_already_in_flight`.
  - If missing or `status IN ('processed', 'failed')`: insert or reset to `status = 'pending'`, `attempts = 0`, `fanout_cursor = 0`, `fanout_upper_bound = $bound`, `available_at = now()`, `queued_at = now()`, `processed_at = NULL`, `failed_at = NULL`, `last_error = NULL`, `lease_token = NULL`, `lease_expires_at = NULL`.
- Commit and enqueue `OutboxDispatchWorker` (existing recipients are skipped via `ON CONFLICT (dedupe_key) DO NOTHING`, delivering only to newly eligible recipients without duplicate spam!).

---

## 3. HTTP API contracts (`API-98..101` + `API-47` view enhancement)

All endpoints require `RequireAdmin` and emit `Cache-Control: no-store`.

### 3.1. `API-98` — `POST /api/v1/admin/emails/preview`

- **Request body:**
  ```json
  {
    "email_type": "speaker_submission_reviewed",
    "event_id": "3f2e0000-0000-4000-8000-000000000001",
    "recipient_name": "Nguyễn Văn An",
    "variant": {
      "decision": "approved",
      "fallback_source": false,
      "outcome_reason": "event_started",
      "location_type": "hybrid",
      "topic_title": "Kiến trúc Rust bất đồng bộ với Tokio"
    }
  }
  ```
  *(All fields except `email_type` are optional; sensible Vietnamese sample defaults are filled in when omitted.)*
- **Response `200 OK`:**
  ```json
  {
    "email_type": "speaker_submission_reviewed",
    "family": "event_notification",
    "subject": "[THỬ NGHIỆM] Kết quả xét duyệt đề xuất diễn giả...",
    "text": "...",
    "html": "..."
  }
  ```

### 3.2. `API-99` — `POST /api/v1/admin/emails/send-test`

- **Request body:** Same as `API-98` plus optional `"to_email": "admin@example.com"` (defaults to `admin.user.email`).
- **Behavior:** Checks `settings.admin_manual_email.enabled`, validates `to_email` against `test_allow_any_recipient` policy (`403 test_recipient_restricted`), checks per-Admin test window rate limit (`429` + `Retry-After`), acquires `RateLimiter` permit, prefixes `subject` with `"[THỬ NGHIỆM] "` and injects top test-notice banner into `text` & `html`, sends via `Mailer::deliver_now`.
- **Response `200 OK`:**
  ```json
  {
    "sent": true,
    "email_type": "speaker_submission_reviewed",
    "to_email_masked": "a***@example.com",
    "subject": "[THỬ NGHIỆM] ..."
  }
  ```

### 3.3. `API-100` — `POST /api/v1/admin/emails/dispatch`

- **Request body:**
  ```json
  {
    "email_type": "event_reminder_24h",
    "scope": "single_user",
    "user_id": "8a100000-0000-4000-8000-000000000012",
    "event_id": "3f2e0000-0000-4000-8000-000000000001",
    "submission_id": null
  }
  ```
  - For Auth types (`verification`, `password_reset`, `email_ownership`): `user_id` required (`event_id` must be `null`).
  - For Single-Recipient Participation types: `event_id` + `user_id` required (`submission_id` optional disambiguator).
  - For Event-Level types (`event_published`, `event_cancelled`, `event_schedule_changed`, `event_reminder_24h`): `event_id` required; `scope` is `"single_user"` (requires `user_id`) or `"event_audience"` (`user_id` must be `null`).
- **Response `202 Accepted`:**
  - Tagged union `ManualDispatchResponse`:
    - `kind = "auth_queued"`: `{ kind, email_type, user_id, recipient_email_masked }`
    - `kind = "notification_queued"`: `{ kind, email: AdminEmailView }`
    - `kind = "fanout_queued"`: `{ kind, email_type, event_id, outbox_status: "pending" }`
- **Domain precondition error codes (`409 Conflict`):**
  - `user_not_active`, `already_verified`, `user_email_not_verified`, `email_ownership_already_proven`, `email_ownership_unproven`, `recipient_opted_out`, `event_status_mismatch`, `event_already_started`, `participation_not_found`, `participation_status_mismatch`, `fallback_not_unavailable`, `email_already_in_flight`, `outbox_already_in_flight` (plus `429 too_many_requests` with `Retry-After` on auth resend cooldown).

### 3.4. `API-101` — `POST /api/v1/admin/email-notifications/{notification_id}/resend`

- Generalizes `API-48` (`/retry`, which remains untouched for `status == 'failed'` compatibility) to any terminal row (`sent`, `failed`, or `skipped`):
  1. Validates the row currently passes live DB eligibility (`409` with specific code if still ineligible, e.g. `email_ownership_unproven` or `event_already_started`).
  2. Resets row to `pending` (with fresh `message_id` if prior status was `sent`) and enqueues `SendEmailNotificationWorker`.
  3. Returns `202 Accepted` `AdminEmailView` (with additive `skipped_reason: Option<String>` added to `AdminEmailView` on `API-47`/`48`/`100`/`101`).

---

## 4. Frontend UX contract

1. **`ManualEmailModal.tsx` (`frontend/src/components/admin/ManualEmailModal.tsx`):**
   - Accessible modal with two top-level mode tabs:
     - **Tab 1 — `Gửi thực tế (Operational)`**:
       - Email type selector grouped cleanly into **Tài khoản & Xác thực (3)**, **Sự kiện chung (4)**, and **Đăng ký / Waitlist / Diễn giả (7)**.
       - Displays a concise contextual callout showing the exact DB state required for the chosen type (e.g., *"Yêu cầu: Sự kiện đang công bố, chưa bắt đầu; người nhận là Người tham dự đã xác nhận hoặc Diễn giả đã duyệt"*).
       - Searchable User picker (calling `GET /api/v1/admin/users?q=...`) and Event picker (calling `GET /api/v1/admin/events?q=...`), plus `Một người nhận` vs `Toàn bộ người đủ điều kiện của sự kiện` radio toggle for the 4 event-level types.
       - Submits `POST /api/v1/admin/emails/dispatch` (`API-100`) and refreshes the notification table.
     - **Tab 2 — `Xem trước & Gửi thử ([THỬ NGHIỆM])`**:
       - Select any of the **14 email types** + variant controls (`approved` / `rejected`, `fallback_source`, `location_type`, optional real Event context).
       - Live preview pane (`API-98`) with **Tiêu đề & Nội dung văn bản (`text.t`)** and **Mã nguồn HTML (`html.t`)** tabs (zero `dangerouslySetInnerHTML`, 100% CSP-compliant).
       - Test recipient input (defaulting to current Admin's `user.email`) + **"Gửi email thử nghiệm"** button (`API-99`).
2. **Entry points across Admin pages:**
   - `AdminNotificationsPage.tsx`: Primary **"Gửi email thủ công"** header CTA + `skipped_reason` display in the error/reason column + **"Gửi lại"** button enabled on `sent`, `failed`, and `skipped` rows (`API-101`).
   - `AdminUserDetailPage.tsx`: **"Gửi email thủ công"** button opening `ManualEmailModal` pre-filled with that user (`user_id`, `name`, `email`).
   - `AdminEventDetailPage.tsx` (`Thông báo email` tab): **"Gửi email sự kiện / nhắc lịch"** button opening `ManualEmailModal` pre-filled with that event (`event_id`, `title`, `status`).

---

## 5. File and interface map

| File | Planned change |
|---|---|
| `src/settings.rs` & `config/{development,test,production}.yaml` | Add `AdminManualEmailSettings` (`enabled`, `test_allow_any_recipient`, `test_max_per_window`, `test_window_seconds`) + boot validation tests. |
| `src/models/email_notifications.rs` & `src/models/outbox_events.rs` | Add `upsert_or_reset_for_manual_send` (with fresh `Message-ID` when prior status was `sent`) and `upsert_or_rearm_fanout` helpers. |
| `src/services/admin_manual_emails.rs` (new, exported in `src/services/mod.rs`) | Implement `preview_template` (`API-98`), `send_test_email` (`API-99` + per-Admin window limiter + `RateLimiter`), `dispatch_operational` (`API-100` covering all 14 email types), and `resend_notification` (`API-101`). |
| `src/views/notifications.rs` | Add `skipped_reason: Option<String>` to `AdminEmailView`, plus `EmailPreviewView`, `SendTestEmailView`, and `ManualDispatchView`. |
| `src/controllers/admin_notifications.rs` | Wire `POST /emails/preview` (`API-98`), `POST /emails/send-test` (`API-99`), `POST /emails/dispatch` (`API-100`), and `POST /email-notifications/{notification_id}/resend` (`API-101`) with `Cache-Control: no-store` and `429 Retry-After` header support. |
| `tests/requests/admin_manual_emails.rs` (registered in `tests/requests/mod.rs`) | End-to-end HTTP + worker + Fake SMTP tests covering all 14 preview/test renders, all 14 operational dispatch paths, negative DB-state mismatch guards (`409`), `v1.6` ownership & opt-out enforcement, fresh `Message-ID` on `sent` resend, and `test_allow_any_recipient` guardrails. |
| `frontend/src/types/api.ts` & `frontend/src/lib/api.ts` | Sync `AdminEmailView` (`event`, `last_error_code`, `failed_at`, `skipped_reason`), add `ManualEmailType` (14 literals), preview/test/dispatch request & response types, and API client helpers. |
| `frontend/src/components/admin/ManualEmailModal.tsx` & `ManualEmailModal.test.tsx` | Operational + `[THỬ NGHIỆM]` Preview/Test modal covering all 14 email types. |
| `frontend/src/pages/admin/{AdminNotificationsPage,AdminUserDetailPage,AdminEventDetailPage}.tsx` | Wire `ManualEmailModal`, `skipped_reason` badge/text, and row-level `"Gửi lại"` (`API-101`). |

---

## 6. Implementation tasks

### Task 1: Settings, `AdminEmailView.skipped_reason`, and model upsert/re-arm helpers

**Files:**
- Modify: `src/settings.rs`, `config/{development,test,production}.yaml`, `src/models/{email_notifications,outbox_events}.rs`, `src/views/notifications.rs`

- [ ] **Step 1: Write failing unit/DB tests** for `AdminManualEmailSettings::validate`, `email_notifications::upsert_or_reset_for_manual_send` (verifying `ck_email_notifications_fields` & `ck_email_notifications_lease` hold across `sent → pending`, `skipped → pending`, `failed → pending`, fresh `Message-ID` only on `sent → pending`, and `409` on `pending`/`sending`), and `outbox_events::upsert_or_rearm_fanout` (`max(users.id)` vs `max(event_participations.id)`).
- [ ] **Step 2: Implement settings, `AdminEmailView.skipped_reason`, and model helpers.**
- [ ] **Step 3: Run `cargo test settings` and `cargo test email_notifications`** and verify green.

### Task 2: Template Preview (`API-98`) & `[THỬ NGHIỆM]` Test Send (`API-99`) for all 14 email types

**Files:**
- Create: `src/services/admin_manual_emails.rs`, `tests/requests/admin_manual_emails.rs`
- Modify: `src/services/mod.rs`, `src/controllers/admin_notifications.rs`, `tests/requests/mod.rs`

- [ ] **Step 1: Write failing integration tests** iterating over **all 14 `ManualEmailType` variants**:
  - `API-98` returns `200` with non-empty `subject`, `text`, and `html`, never leaks `online_url` even when given a real hybrid/online `event_id`, and writes `0` rows to `users` / `outbox_events` / `email_notifications`.
  - `API-99` delivers `[THỬ NGHIỆM]`-prefixed mail via Fake SMTP to Admin's address, blocks non-admin `to_email` (`403 test_recipient_restricted`) when `test_allow_any_recipient = false`, and enforces `429` + `Retry-After` when exceeding `test_max_per_window`.
- [ ] **Step 2: Implement `preview_template`, `send_test_email`, and controller routes.**
- [ ] **Step 3: Run `cargo test --test requests admin_manual_emails`** and verify green.

### Task 3: State-Validated Operational Dispatch (`API-100`) & Row Resend (`API-101`) across all 14 types

**Files:**
- Modify: `src/services/admin_manual_emails.rs`, `src/controllers/admin_notifications.rs`, `tests/requests/admin_manual_emails.rs`

- [ ] **Step 1: Write failing integration tests** covering:
  1. **Auth operational sends (`verification`, `password_reset`, `email_ownership`):** verifies `AuthEmailWorker` delivers working CSPRNG links, `email_ownership` sets `email_ownership_request_tv == user.token_version` so `API-59` confirmation succeeds, raw token never appears in `API-100` JSON, and state mismatches (`already_verified`, `email_ownership_unproven` under `v1.6` policy) return `409`.
  2. **All 11 Event/Participation operational sends:** happy-path delivery + `409` rejection when DB status contradicts the requested email type (e.g., `attendee_application_reviewed` on a `pending` row, `event_published` to an opted-out user, `event_cancelled` on a `published` event, `event_reminder_24h` on a past event).
  3. **Re-sending an already `sent` notification (`API-100` & `API-101`):** resets to `pending`, delivers via `SendEmailNotificationWorker` with a **new** `Message-ID` distinct from the original `Message-ID`, and rejects `409 email_already_in_flight` while `pending`/`sending`.
  4. **Event-wide `event_audience` fan-out (`event_reminder_24h`, `event_published`):** delivers to newly eligible participants while skipping recipients who already received it.
- [ ] **Step 2: Implement `dispatch_operational` and `resend_notification`.**
- [ ] **Step 3: Run `cargo test --test requests admin_manual_emails` and `cargo test --test requests admin_notifications`** and verify green.

### Task 4: Frontend `ManualEmailModal` & Admin page integrations

**Files:**
- Create: `frontend/src/components/admin/ManualEmailModal.tsx`, `frontend/src/components/admin/ManualEmailModal.test.tsx`
- Modify: `frontend/src/types/api.ts`, `frontend/src/lib/api.ts`, `frontend/src/pages/admin/{AdminNotificationsPage,AdminUserDetailPage,AdminEventDetailPage}.tsx` (+ Vitest tests)

- [ ] **Step 1: Write Vitest tests** for `ManualEmailModal` (both `Gửi thực tế` and `Xem trước & Gửi thử` tabs across auth, single-user event, and audience fan-out modes), `AdminNotificationsPage` (`skipped_reason` rendering + `"Gửi lại"` on `sent`/`skipped`/`failed` rows), and contextual launch from `AdminUserDetailPage` / `AdminEventDetailPage`.
- [ ] **Step 2: Implement `ManualEmailModal` and Admin page entry points.**
- [ ] **Step 3: Run full verification gates:**
  - `cargo fmt --all --check`
  - `cargo clippy --all-targets -- -D warnings`
  - `cargo test`
  - `npm.cmd --prefix frontend run lint`
  - `npm.cmd --prefix frontend test`
  - `npm.cmd --prefix frontend run build`

---

## 7. Completion criteria & review questions for user

Before authorizing implementation, please confirm if these details look right:

1. **All 14 email types covered with zero schema migration (`API-98..101`):** Covers all 3 Auth types (`verification`, `password_reset`, `email_ownership`) + all 11 Event/Participation types (`event_published`, `event_cancelled`, `event_schedule_changed`, `event_reminder_24h`, `attendee_application_received/reviewed`, `waitlist_joined/promoted`, `speaker_fallback_unavailable`, `speaker_submission_received/reviewed`), plus row-level **"Gửi lại"** on `sent`/`skipped`/`failed` rows in `/admin/notifications`.
2. **Production test-recipient restriction (`test_allow_any_recipient: false` in `production.yaml`):** Allows `[THỬ NGHIỆM]` test sends to any address in dev/test (Mailpit), while restricting test recipients in production to active Admin emails so the endpoint can never be abused to send mail to external non-admins. Keep this default?
3. **Fresh `Message-ID` on intentional `sent` resends:** Mints a new `Message-ID` when an Admin re-sends a previously `sent` notification so Gmail/Outlook delivers the new email instead of deduplicating it. Confirm?
