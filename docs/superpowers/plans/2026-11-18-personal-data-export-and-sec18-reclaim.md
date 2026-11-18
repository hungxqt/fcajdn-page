# Self-Service Personal Data Export (Decree 13/2023/NĐ-CP) & SEC-18 Squatting Reclaim Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names (and execute `modern-web-guidance` first before writing frontend HTML/CSS/TSX) when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `docs/superpowers/2026-11-17-feature-recommendations.md`, `install.ps1`, or any other plan during planning.

**Goal:** Provide every active, verified member with a password-confirmed, rate-limited self-service JSON personal data export compliant with Vietnam's Decree 13/2023/NĐ-CP (Arts. 9 & 14) and GDPR Art. 20 (`API-166`), and harden `identity::register_in_tx` (`API-01`) to reclaim stale unverified squatted accounts (`SEC-18`), eliminating the attacker-chosen `name` and `subscribe_event_announcements` opt-in carryover documented at [`docs/security-review.md:225-228`](file:///C:/cmd-folder/fcaj-sharing/web-source/docs/security-review.md#L225-L228).

**Architecture:**
1. **Password-confirmed, `BL-06` owner-only JSON Portability Archive (`API-166`):** `POST /api/v1/me/data-export` requires `CurrentUser` (`status = 'active'` and `email_verified_at IS NOT NULL`, else `403 email_not_verified`) + `current_password` verified outside DB locks via `verify_blocking` ([`identity.rs:184-193`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs#L184-L193)) + `SEC-02` `record_failed_login` ([`identity.rs:530-552, 690-703`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs#L530-L552), returning `401 invalid_credentials` on both locked accounts and wrong passwords), Nginx `zone=auth` ([`nginx.conf.template:100-106`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/nginx/nginx.conf.template#L100-L106)), and `1/hour` cooldown (`users.last_data_export_at`). Runs inside a single `REPEATABLE READ READ ONLY` transaction (`SET LOCAL statement_timeout = '5s'`), streaming a schema-versioned UTF-8 JSON attachment (`Cache-Control: no-store`, `X-Content-Type-Options: nosniff`) via Bearer `fetch` + `Blob` on [`AccountPage.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/pages/me/AccountPage.tsx#L338-L365). **Strict `BL-06` / `API3` redaction** ([`security-review.md:258`](file:///C:/cmd-folder/fcaj-sharing/web-source/docs/security-review.md#L258), [`registrations.rs:50-62`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/views/registrations.rs#L50-L62)): scopes every query to the authenticated owner (`actor.id`) using public `pid` UUIDs (`to_regclass`-guarded for Wave 3/4/5 tables) and **strips** all internal `BIGINT` IDs, password/token hashes, `api_key`, `ticket_code`, S3 `object_key`s, `events.online_url`, and foreign Admin/staff actor IDs & override reasons (`reviewed_by`, `promoted_by`, `promotion_override_reason`, `approval_override_reason`, `granted_by`, `grant_reason`, `revoked_by`, `revoked_reason`, `fifo_override_reason`, `checked_in_by`, `actor_user_id`, `account_verification_audits.reason`).
2. **`REVOKE DELETE`-safe `SEC-18` squatting reclaim on `API-01` ([`identity.rs:252-304`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs#L252-L304)):** Switch `register_in_tx` from `ctx.db.begin()` to `begin_locking_tx(&ctx.db)` ([`mod.rs:35-40`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/mod.rs#L35-L40), `SET LOCAL lock_timeout = '3s'`) + `Model::find_by_email_for_update`; if an existing row has `status = 'active'`, `email_verified_at IS NULL`, `email_ownership_verified_at IS NULL`, zero `event_participations`, and `email_verification_requested_at < now() - interval '48 hours'`, overwrite `name` + `password` in place, clear `email_verification_token = NULL`, `email_verification_sent_at = NULL`, `failed_login_attempts = 0`, `locked_until = NULL`, bump `token_version` (`checked_next_i32`) and `email_verification_generation` (`checked_next_i32`), reset `notification_preferences` strictly to the new caller's `subscribe_event_announcements` choice, and enqueue fresh verification mail (preserving identical `202 Accepted` behavior and **never** unsuspending suspended rows or touching `email_verified_at IS NOT NULL` rows).

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17, React 19, TypeScript, Vite, Vitest, and Testing Library. Zero new Rust crates, zero new npm packages, zero new background workers.

**Spec:** Wave 5 Finding 38 (board `#107` Rank #8, addressing `docs/security-review.md` `SEC-18`, Vietnam Decree 13/2023/NĐ-CP Arts. 9 & 14 / GDPR Art. 20, and `BL-06` / `API3` redaction baseline) and sections 1–6 below. Assigned API IDs: **`API-166`** (`POST /api/v1/me/data-export`), plus `SEC-18` squatting reclaim hardening on `API-01` (`POST /api/v1/auth/register`). Baseline references: [`src/services/identity.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs), [`src/services/mod.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/mod.rs), [`src/controllers/me.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/controllers/me.rs), [`src/views/registrations.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/views/registrations.rs), [`src/models/account_verification_audits.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/account_verification_audits.rs), [`src/tasks/purge_history.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/tasks/purge_history.rs), [`deploy/postgres/harden.sql`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql), [`deploy/nginx/nginx.conf.template`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/nginx/nginx.conf.template), [`config/production.yaml`](file:///C:/cmd-folder/fcaj-sharing/web-source/config/production.yaml), [`src/app.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs), `AGENTS.md`, and `.claude/skills/loco/{SKILL,doctrine}.md`. All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **"Generate, then edit."** Generate scaffolding via:
  - `cargo loco generate migration add_user_last_data_export_at`
  Register the migration at `// inject-above` in `migration/src/lib.rs`, run `cargo loco db migrate` and `cargo loco db entities`, and never hand-edit `src/models/_entities/` or already-applied migrations.
- **"Use the batteries."** Add zero Rust crates and zero npm packages. Reuse `CurrentUser`, `ValidJson`, `begin_locking_tx` (`SET LOCAL lock_timeout = '3s'`), `verify_blocking`, `record_failed_login`, `AppSettings`, `Modal`, `Card`, `Badge`, `Alert`, and `Button`.
- **"Fat model, slim controller."** Place data-gathering queries and redaction on a new `src/services/data_export.rs`; place SEC-18 reclaim logic within existing `identity::register_in_tx`; keep HTTP controllers thin.
- **Hard security, concurrency & domain invariants (CRITICAL):**
  1. **Active verified account + password confirmation outside DB locks (`SEC-02`):** `API-166` requires `user.status == 'active'` and `user.email_verified_at.is_some()` (`AppError::EmailNotVerified` `403 email_not_verified` otherwise, matching [`identity.rs:587-589`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs#L587-L589) so an unverified `SEC-18` squatter can never export data). Following [`identity::change_password`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs#L688-L703), `user.locked_until.is_some_and(|until| until > now())` returns `AppError::InvalidCredentials` (`401 invalid_credentials`) immediately without running Argon2; otherwise `current_password` is verified via `verify_blocking` ([`identity.rs:184-193`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs#L184-L193)) outside any transaction, and mismatches call `record_failed_login` ([`identity.rs:530-552`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs#L530-L552)) and return `AppError::InvalidCredentials` (`401 invalid_credentials`).
  2. **`REPEATABLE READ READ ONLY` isolation (`API-166`):** The data export snapshot runs inside a single `REPEATABLE READ READ ONLY` transaction with `SET LOCAL statement_timeout = '5s'` to prevent write amplification and limit long-running queries. All queries are scoped to the authenticated owner (`actor.id`) via direct owner columns or `event_participations` / `speaker_submissions` joins.
  3. **`BL-06` / `API3` redaction (`API-166`):** Every table query returns only fields the owner should see, matching the exact columns in `src/models/_entities/*.rs`. **Stripped fields:** all internal `BIGINT` `id` and FK columns, `password`, `reset_token`, `reset_sent_at`, `reset_requested_at`, `email_verification_token`, `email_verification_sent_at`, `magic_link_token`, `magic_link_expiration`, `api_key`, `ticket_code`, `token_version`, `failed_login_attempts`, `locked_until`, S3 `object_key`s (`user_avatars.object_key`, `speaker_submission_files.object_key`), `events.online_url`, foreign Admin/staff actor IDs (`reviewed_by`, `promoted_by`, `granted_by`, `revoked_by`, `checked_in_by`, `actor_user_id`, `status_changed_by`), and Admin internal/override fields (`promotion_override_reason`, `approval_override_reason`, `approval_priority_overridden`, `approval_skipped_head_participation_id`, `approval_priority_rank_at_decision`, `original_waitlist_position`, `grant_reason`, `revoked_reason`, `fifo_override_reason`, `original_fifo_position`, `status_reason`, `account_verification_audits.reason`). Every entity is identified by its public `pid` UUID only.
  4. **`SEC-18` reclaim never unsuspends & scrubs squatter state (`API-01`):** The squatting reclaim path **strictly requires** `existing.status = 'active' AND existing.email_verified_at IS NULL AND existing.email_ownership_verified_at IS NULL`. Rows with `status = 'suspended'` or `status = 'deactivated'` are **never** touched (preserving Admin-initiated suspension at [`identity.rs:798-819`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs#L798-L819)). Rows with any `event_participations` are **never** reclaimed. When reclaiming in place, clear `email_verification_token = NULL`, `email_verification_sent_at = NULL`, `failed_login_attempts = 0`, `locked_until = NULL`, and bump both `token_version` and `email_verification_generation` via `checked_next_i32`.
  5. **`SEC-18` reclaim uses `begin_locking_tx` ([`mod.rs:35-40`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/mod.rs#L35-L40)):** Replaces `ctx.db.begin()` with `begin_locking_tx(&ctx.db)` which sets `SET LOCAL lock_timeout = '3s'`, preventing unbounded lock waits. Uses `Model::find_by_email_for_update` (new `FOR UPDATE` finder) instead of the existing `Model::find_by_email` to serialize concurrent registration attempts on the same email.
  6. **`1/hour` cooldown via `users.last_data_export_at`:** Prevents abuse by enforcing `last_data_export_at IS NULL OR last_data_export_at < now() - interval '1 hour'` checked inside the read-only transaction, then stamped via a separate single-statement `UPDATE` after the response is built. The cooldown is **per-user**, not global.
  7. **Nginx `zone=auth` rate-limiting (`API-166`):** The `POST /api/v1/me/data-export` route must be added under `zone=auth` ([`nginx.conf.template:93-98`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/nginx/nginx.conf.template#L93-L98)) alongside other password-oracle endpoints, matching the existing `POST /api/v1/me/password` pattern ([`nginx.conf.template:100-106`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/nginx/nginx.conf.template#L100-L106)).
  8. **Strict CSP compliance (`style-src 'self'`):** Zero inline `style={{ ... }}` attributes in any new or modified `.tsx` file; all layout rules live in CSS files (`frontend/src/styles/global.css`).
  9. **`to_regclass`-guarded Wave 3/4/5 table queries (`API-166`):** Since Wave 3–5 tables (`event_staff_assignments`, `user_sessions`, `user_passkeys`, `user_calendar_feeds`, etc.) may not exist yet, the data export service uses `to_regclass('public.<table>') IS NOT NULL` guards in the read-only transaction to conditionally include their data, ensuring forward-compatible graceful degradation.
- Future verification commands before completion: `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-18. Recheck before implementation.

| Existing file | Verified current behavior |
|---|---|
| [`src/services/identity.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs) (lines 252–304) | `register_in_tx` opens `ctx.db.begin()` **without** `lock_timeout`, uses `Model::find_by_email` (non-locking), and always inserts a new row on `EntityNotFound`. On `UNIQUE_VIOLATION` race, returns `Ok(None)`. Never reclaims stale unverified rows. |
| [`src/services/mod.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/mod.rs) (lines 35–40) | `begin_locking_tx` opens a transaction and immediately sets `SET LOCAL lock_timeout = '3s'`. |
| [`src/services/identity.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs) (lines 184–193, 530–552) | `verify_blocking` runs Argon2 verification off the async runtime via `spawn_blocking` with semaphore. `record_failed_login` atomically increments `failed_login_attempts` and sets `locked_until` on threshold breach. |
| [`src/services/identity.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs) (lines 798–819) | `suspend_in_tx` sets `status = 'suspended'`, bumps `token_version`, clears reset tokens. |
| [`src/controllers/me.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/controllers/me.rs) (lines 153–165) | Routes: `GET /me`, `PATCH /me`, `POST /me/password`, `POST /me/email-ownership/requests`, `POST /me/email-ownership/confirm`, `GET /me/email-ownership-policy`. No data export route exists. |
| [`src/views/registrations.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/views/registrations.rs) (lines 50–62) | `MyRegistrationApplicationView` strips `reviewed_by`, `promoted_by`, exposing only `reason`, `source_type`, `source_speaker_submission_id`, timestamps, and `review_note`. Establishes the `BL-06` owner-only redaction pattern. |
| [`docs/security-review.md`](file:///C:/cmd-folder/fcaj-sharing/web-source/docs/security-review.md) (lines 225–228) | `SEC-18 (INFO)`: documents that anyone can register a victim's email first with attacker-chosen `name` and `event_published` opt-in; when the victim later resets password, the attacker's choices persist. |
| [`docs/security-review.md`](file:///C:/cmd-folder/fcaj-sharing/web-source/docs/security-review.md) (line 258) | `API3` controls: views never carry numeric IDs, hashes, `api_key`, tokens, or lockout counters; `online_url` only for managers and registered/approved viewers. |
| [`src/models/account_verification_audits.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/account_verification_audits.rs) (lines 108–125) | `AuditWithActor` and `NewAudit` structs; audit trail is append-only (`REVOKE UPDATE, DELETE` in [`harden.sql:9`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql#L9)). No `/me/*` read route for audits. |
| [`migration/src/m20261901_000001_unified_capacity_priority_and_extra_slots.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/m20261901_000001_unified_capacity_priority_and_extra_slots.rs) (lines 202–242) | `event_extra_slot_allocations` with `granted_by`, `grant_reason`, `revoked_by`, `revoked_reason`, `fifo_override_reason`—all foreign Admin/staff fields that must be stripped from the data export. |
| [`src/tasks/purge_history.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/tasks/purge_history.rs) (lines 26–57) | `purge` deletes old `email_notifications` and `outbox_events` only. Never reclaims unverified `users` rows under `REVOKE DELETE`. |
| [`frontend/src/pages/me/AccountPage.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/pages/me/AccountPage.tsx) (lines 338–365) | Notification preferences section with toggle buttons. No data export section exists. |
| [`src/app.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs) (lines 160–190) | `App::truncate` lists child-first truncation order. No data-export-specific tables to add (only `users.last_data_export_at` column). |
| [`deploy/postgres/harden.sql`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql) (all) | `REVOKE DELETE ON users` (line 7), `REVOKE UPDATE, DELETE ON account_verification_audits` (line 9). No changes needed for this plan (no new tables). |
| [`deploy/nginx/nginx.conf.template`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/nginx/nginx.conf.template) (all) | `zone=auth` on `/api/v1/auth/` (lines 93–98) and `= /api/v1/me/password` (lines 100–106). `POST /api/v1/me/data-export` needs a new `zone=auth` location block. |
| [`config/production.yaml`](file:///C:/cmd-folder/fcaj-sharing/web-source/config/production.yaml) (lines 53–56) | CSP: `style-src 'self'`; `X-Frame-Options: "DENY"`. |

### Data Export Table Coverage & Redaction Matrix

The data export covers **14 live tables** (`src/models/_entities/*.rs`) scoped strictly to `actor.id` (directly or via `event_participations` / `speaker_submissions` joins), plus `to_regclass`-guarded future tables:

| Table (`_entities/*.rs`) | Owner Scope & Joins | Included Fields (public `pid` UUIDs, timestamps, owner-visible data) | Stripped Fields (internal BIGINT IDs, secrets, Admin actor/override data) |
|---|---|---|---|
| `users` | `id = actor.id` | `pid`, `email`, `name`, `role`, `status`, `email_verified_at`, `account_verification_method`, `email_ownership_verified_at`, `last_login_at`, `created_at`, `updated_at` | `id`, `password`, `api_key`, `reset_token`, `reset_sent_at`, `reset_requested_at`, `email_verification_token`, `email_verification_sent_at`, `email_verification_generation`, `email_verification_purpose`, `email_verification_requested_at`, `magic_link_token`, `magic_link_expiration`, `token_version`, `failed_login_attempts`, `locked_until`, `password_reset_generation`, `avatar_version`, `email_ownership_request_tv`, `status_reason`, `status_changed_at`, `status_changed_by`, `last_data_export_at` |
| `user_avatars` | `user_id = actor.id` | `pid`, `content_type`, `size_bytes`, `width`, `height`, `status`, `activated_at`, `created_at`, `updated_at` | `id`, `user_id`, `attempt_id`, `object_key`, `sha256`, `base_version`, `retired_reason`, `retired_at`, `purge_after`, `object_deleted_at`, `next_cleanup_at`, `cleanup_attempts`, `upload_expires_at` |
| `account_verification_audits` | `target_user_id = actor.id` | `pid`, `event_kind`, `method`, `source`, `verified_at`, `created_at` | `id`, `target_user_id`, `actor_user_id`, `reason` (Admin manual-verification override reason on `API-57`, per `BL-06`) |
| `notification_preferences` | `user_id = actor.id` | `notification_type`, `email_enabled`, `consented_at`, `created_at`, `updated_at` | `id`, `user_id` |
| `event_participations` | `user_id = actor.id` + `JOIN events e` | `pid`, `event` (`e.pid`, `e.title`), `participation_type`, `status`, `registered_at`, `cancelled_at`, `created_at`, `updated_at` | `id`, `event_id`, `user_id`, `capacity_source` (plus `e.online_url` never selected) |
| `attendee_applications` | `JOIN event_participations ep ON ep.id = participation_id WHERE ep.user_id = actor.id` + `JOIN events e` + `LEFT JOIN speaker_submissions ss ON ss.id = source_speaker_submission_id` | `pid`, `participation_pid` (`ep.pid`), `event` (`e.pid`, `e.title`), `reason`, `source_type`, `source_speaker_submission_id` (resolved to `Option<Uuid>` `ss.pid`, matching [`registrations.rs:55-56`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/views/registrations.rs#L55-L56)), `submitted_at`, `waitlisted_at`, `promoted_at`, `reviewed_at`, `review_note`, `created_at`, `updated_at` | `id`, `participation_id`, `participation_type`, `source_speaker_submission_id` (raw BIGINT), `reviewed_by`, `promoted_by`, `promotion_override_reason`, `promotion_mode`, `original_waitlist_position`, `approval_priority_overridden`, `approval_override_reason`, `approval_skipped_head_participation_id`, `approval_priority_rank_at_decision` |
| `event_extra_slot_allocations` | `beneficiary_user_id = actor.id` + `JOIN events e` + `JOIN event_participations ep` | `pid`, `event` (`e.pid`, `e.title`), `participation_pid` (`ep.pid`), `status`, `fifo_override`, `created_at`, `consumed_at`, `released_at`, `updated_at` | `id`, `event_id`, `participation_id`, `application_id`, `beneficiary_user_id`, `granted_by`, `grant_reason`, `fifo_override_reason`, `original_fifo_position`, `revoked_by`, `revoked_reason` |
| `speaker_submissions` | `JOIN event_participations ep ON ep.id = participation_id WHERE ep.user_id = actor.id` + `JOIN events e` | `pid`, `event` (`e.pid`, `e.title`), `participation_pid` (`ep.pid`), `status` (`ep.status`), `participation_type`, `topic_title`, `topic_description`, `speaker_bio`, `tags`, `estimated_duration_minutes`, `notes_to_admin`, `submitted_at`, `reviewed_at`, `review_note`, `session_starts_at`, `session_ends_at`, `session_room`, `display_order`, `speaker_share_slides`, `admin_share_slides_approved`, `created_at`, `updated_at` | `id`, `participation_id`, `reviewed_by` |
| `speaker_submission_files` | `JOIN speaker_submissions ss ON ss.id = submission_id JOIN event_participations ep ON ep.id = ss.participation_id WHERE ep.user_id = actor.id AND uploaded_by = actor.id` | `pid`, `submission_pid` (`ss.pid`), `original_filename`, `file_kind`, `content_type`, `declared_size_bytes`, `size_bytes`, `status`, `completed_at`, `created_at`, `updated_at` | `id`, `submission_id`, `uploaded_by`, `object_key`, `upload_expires_at`, `ended_at`, `rejection_reason`, `object_deleted_at` |
| `speaker_submission_fallbacks` | `JOIN speaker_submissions ss ON ss.id = submission_id JOIN event_participations ep ON ep.id = ss.participation_id JOIN events e ON e.id = ep.event_id LEFT JOIN event_participations act_ep ON act_ep.id = activated_participation_id WHERE ep.user_id = actor.id` | `pid`, `submission_pid` (`ss.pid`), `event` (`e.pid`, `e.title`), `attendee_reason`, `intent_status`, `outcome_reason`, `activated_participation_pid` (`act_ep.pid`), `requested_at`, `resolved_at`, `created_at`, `updated_at` | `id`, `submission_id`, `activated_participation_id` |
| `event_tickets` | `JOIN event_participations ep ON ep.id = participation_id JOIN events e ON e.id = ep.event_id WHERE ep.user_id = actor.id` | `pid`, `event` (`e.pid`, `e.title`), `participation_pid` (`ep.pid`), `participation_type` (`ep.participation_type`), `issued_at`, `created_at`, `updated_at` | `id`, `participation_id`, `ticket_code` |
| `event_check_ins` | `user_id = actor.id` + `JOIN event_tickets et` + `JOIN events e` | `pid`, `ticket_pid` (`et.pid`), `event` (`e.pid`, `e.title`), `method`, `checked_in_at`, `created_at`, `updated_at` | `id`, `ticket_id`, `event_id`, `user_id`, `checked_in_by` |
| `event_feedbacks` | `user_id = actor.id` + `JOIN events e` | `pid`, `event` (`e.pid`, `e.title`), `overall_rating`, `comment`, `created_at`, `updated_at` | `id`, `event_id`, `participation_id`, `user_id` |
| `speaker_session_feedbacks` | `user_id = actor.id` + `JOIN speaker_submissions ss` + `JOIN events e` | `pid`, `submission` (`ss.pid`, `ss.topic_title`), `event` (`e.pid`, `e.title`), `rating`, `comment`, `created_at`, `updated_at` | `id`, `event_id`, `submission_id`, `attendee_participation_id`, `user_id` |
| *(Wave 4+, `to_regclass`-guarded)* `event_staff_assignments` | `user_id = actor.id` | `pid`, `event_pid`, `staff_role`, `status`, `revoked_at`, `created_at`, `updated_at` | `id`, `event_id`, `user_id`, `granted_by`, `revoked_by` |

### Proposed product defaults (for user review)

1. **API numbering (`API-166`):** Following `API-01..130` (live workspace) and Wave 5 Findings 31–37 (`API-131..165`), this plan allocates **`API-166`** with zero overlap.
2. **`1/hour` export cooldown:** Prevents resource abuse while still allowing re-download after corrections. Configurable in `settings.data_export.cooldown_minutes` (default `60`, boot-validated `1..=1440`).
3. **48-hour staleness threshold for SEC-18 reclaim:** An unverified account must have `email_verification_requested_at < now() - 48h` before it can be reclaimed, giving the original registrant time to verify. Configurable in `settings.auth.squatting_reclaim_hours` (default `48`, boot-validated `1..=720`).
4. **JSON format over ZIP:** A single UTF-8 JSON file (not a ZIP archive) keeps the implementation minimal, avoids new crates, and covers the portability requirement for the data volumes of this platform (single-community meetup, not social media scale).

---

## 2. Database, lock-ordering, and authorization contracts

### 2.1. Schema migration (`add_user_last_data_export_at`)

Forward-only raw SQL migration (no manual `BEGIN`/`COMMIT`; `NOSUPERUSER` `app_owner` compatible):

```sql
SET LOCAL lock_timeout = '5s';

-- Nullable column tracks cooldown; NULL = never exported.
ALTER TABLE users ADD COLUMN last_data_export_at TIMESTAMPTZ NULL;
```

Dev-only `down` migration:
```sql
SET LOCAL lock_timeout = '5s';
ALTER TABLE users DROP COLUMN IF EXISTS last_data_export_at;
```

Required companion updates:
1. **`deploy/postgres/harden.sql`:** No changes needed—`users` already has `REVOKE DELETE` (line 7); the new column is `UPDATE`-able by `app_runtime`.
2. **`deploy/nginx/nginx.conf.template`:** Add a `zone=auth` block for the data-export endpoint:
   ```nginx
   # Data export password oracle (SEC-02 / Decree 13): same budget as login.
   location = /api/v1/me/data-export {
       limit_req zone=auth burst=${PROXY_AUTH_BURST} nodelay;
       error_page 429 = @rate_limited;
       include /etc/nginx/snippets/api-headers.conf;
       proxy_pass http://api_upstream;
   }
   ```
   Insert between the existing `= /api/v1/me/password` block ([`nginx.conf.template:100-106`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/nginx/nginx.conf.template#L100-L106)) and the `= /api/v1/me/avatar` block ([`nginx.conf.template:111-118`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/nginx/nginx.conf.template#L111-L118)).
3. **`src/app.rs` (`App::truncate`):** No changes needed—no new tables are created; only a nullable column is added to `users`.

### 2.2. SEC-18 reclaim flow in `register_in_tx`

**Current flow** ([`identity.rs:252-304`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs#L252-L304)):
```
hash_blocking(password) → ctx.db.begin() → find_by_email (non-locking)
  → EntityNotFound → INSERT → commit
  → Ok(_) → return Ok(None)  // "already exists, same 202"
```

**New flow:**
```
hash_blocking(password) → begin_locking_tx(&ctx.db) → find_by_email_for_update (FOR UPDATE)
  → EntityNotFound → INSERT → commit
  → Ok(existing) →
      IF existing.status = 'active'
         AND existing.email_verified_at IS NULL
         AND existing.email_ownership_verified_at IS NULL
         AND NOT EXISTS (SELECT 1 FROM event_participations WHERE user_id = existing.id LIMIT 1)
         AND existing.email_verification_requested_at < now() - interval '{squatting_reclaim_hours} hours'
      THEN
        let next_gen = checked_next_i32(existing.email_verification_generation, "email_verification_generation")?;
        let next_tv  = checked_next_i32(existing.token_version, "token_version")?;
        UPDATE users SET
          name = p.name,
          password = password_hash,
          token_version = next_tv,
          email_verification_generation = next_gen,
          email_verification_purpose = 'account_verification',
          email_verification_requested_at = now(),
          email_verification_token = NULL,
          email_verification_sent_at = NULL,
          failed_login_attempts = 0,
          locked_until = NULL,
          updated_at = now()
        WHERE id = existing.id;
        -- Delete existing notification_preferences and re-create per new caller's choice
        DELETE FROM notification_preferences WHERE user_id = existing.id;
        IF p.subscribe_event_announcements THEN
          NotificationPreference::upsert(&tx, existing.id, EventPublished, true);
        END IF;
        → commit → Ok(Some(AuthEmailArgs { user_id: existing.id, kind: Verification, generation: next_gen }))
      ELSE
        → return Ok(None)  // verified, suspended, has activity, or too fresh: same silent 202
      END IF
```

Key safety invariants:
- **Never touches `status`:** A reclaimed row keeps `status = 'active'`; suspended/deactivated rows are skipped entirely.
- **Never touches `email_verified_at` or `email_ownership_verified_at`:** Only rows where both are `NULL` qualify.
- **Full squatter hygiene reset:** Clears `email_verification_token = NULL`, `email_verification_sent_at = NULL`, `failed_login_attempts = 0`, and `locked_until = NULL`, and bumps `token_version` (`checked_next_i32`) alongside `email_verification_generation` (`checked_next_i32`) so stale squatter tokens, sessions, or lockouts never carry over.
- **`notification_preferences` is `ON DELETE CASCADE` from `users`** ([`app.rs:189`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs#L189)), and `app_runtime` holds `DELETE` on `notification_preferences` (not listed in [`harden.sql`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql)), so we execute `DELETE FROM notification_preferences WHERE user_id = existing.id` within the transaction + optional `upsert` to match the new caller's consent choice cleanly.
- **`FOR UPDATE` serializes** concurrent registration attempts on the same email, preventing TOCTOU races. The 3s `lock_timeout` from `begin_locking_tx` bounds the wait.
- **Identical `202 Accepted`** response in all cases (new account, existing verified, existing suspended, reclaimed squatter)—zero information leakage.

### 2.3. Data export read-only transaction flow

```mermaid
flowchart TD
    A["POST /api/v1/me/data-export (CurrentUser)"] --> V["Check user.status == 'active' && user.email_verified_at.is_some()"]
    V -->|"Unverified"| V1["403 email_not_verified"]
    V -->|"Verified"| L["Check user.locked_until > now() (no Argon2)"]
    L -->|"Locked"| C1["401 invalid_credentials"]
    L -->|"Not locked"| B["Validate current_password via verify_blocking<br/>(outside any transaction)"]
    B -->|"Invalid"| C["record_failed_login → 401 invalid_credentials"]
    B -->|"Valid"| D["Open REPEATABLE READ READ ONLY tx<br/>SET LOCAL statement_timeout = '5s'"]
    D --> E["Check cooldown: last_data_export_at < now() - 1h"]
    E -->|"Too soon"| F["429 export_cooldown_active<br/>(Retry-After: remaining seconds)"]
    E -->|"OK"| G["Query 14 tables scoped to actor.id<br/>+ to_regclass-guarded Wave 3/4/5 tables"]
    G --> H["Build schema-versioned JSON with BL-06 redaction"]
    H --> I["COMMIT read-only tx"]
    I --> J["UPDATE users SET last_data_export_at = now(), updated_at = now()<br/>(single statement, no tx needed)"]
    J --> K["Return JSON attachment<br/>Cache-Control: no-store"]
```

### 2.4. `AppError` variants

1. `ExportCooldownActive { retry_after_seconds: i64 }` → `429 export_cooldown_active` (`errors: { "retry_after": seconds }`, *"Bạn chỉ có thể tải dữ liệu cá nhân mỗi giờ một lần. Vui lòng thử lại sau."*)
2. Reuses existing `AppError::InvalidCredentials` (`401 invalid_credentials`, matching [`identity::change_password` at `identity.rs:690-703`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs#L690-L703) for both locked accounts and wrong `current_password`), `AppError::EmailNotVerified` (`403 email_not_verified`), and `AppError::AccountSuspended` (`403 account_suspended`).

---

## 3. HTTP API contracts (`API-166` + `SEC-18` hardening on `API-01`)

### 3.1. `API-166` — `POST /api/v1/me/data-export`

- **Auth:** `CurrentUser` requiring `user.status == 'active'` and `user.email_verified_at.is_some()` (`403 email_not_verified` if `email_verified_at IS NULL`, matching [`identity::login` at `identity.rs:587-589`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/identity.rs#L587-L589)).
- **Nginx:** `zone=auth` (matches `POST /api/v1/me/password` pattern).
- **Request body (`ValidJson<DataExportParams>`, `#[serde(deny_unknown_fields)]`):**
  ```json
  {
    "current_password": "hunter2-valid-password"
  }
  ```
- **Responses:**
  - `200 OK` (JSON attachment):
    - Headers: `Content-Type: application/json; charset=utf-8`, `Content-Disposition: attachment; filename="fcaj-data-export-{user_pid}-{date}.json"`, `Cache-Control: no-store`, `X-Content-Type-Options: nosniff`.
    - Body: schema-versioned JSON (see §3.2).
  - `401 unauthorized` — missing/invalid/stale JWT (`tv != user.token_version`).
  - `401 invalid_credentials` — account currently locked (`locked_until > now()`, answered without running Argon2) OR `current_password` mismatch (+ `record_failed_login`, preserving `SEC-02` indistinguishable lockout).
  - `403 email_not_verified` — `user.email_verified_at` is `None`.
  - `403 account_suspended` — suspended user.
  - `429 export_cooldown_active` — `last_data_export_at` within the configured cooldown window (`Retry-After` header + `errors.retry_after` in body).
  - `429 rate_limited` — Nginx `zone=auth` exceeded.

### 3.2. Data export JSON schema (`v1`)

```json
{
  "schema_version": 1,
  "exported_at": "2026-11-18T03:00:00Z",
  "platform": "FCAJ Community Platform",
  "legal_basis": "Vietnam Decree 13/2023/NĐ-CP Arts. 9 & 14",
  "account": {
    "id": "8a100000-0000-4000-8000-000000000012",
    "email": "member@example.com",
    "name": "Nguyễn Văn A",
    "role": "user",
    "status": "active",
    "email_verified_at": "2026-01-15T10:00:00Z",
    "account_verification_method": "email_link",
    "email_ownership_verified_at": "2026-06-01T14:00:00Z",
    "last_login_at": "2026-11-18T02:55:00Z",
    "created_at": "2026-01-15T09:50:00Z",
    "updated_at": "2026-11-01T08:00:00Z"
  },
  "user_avatars": [
    {
      "id": "018f0000-0000-7000-8000-000000000021",
      "content_type": "image/jpeg",
      "size_bytes": 184320,
      "width": 512,
      "height": 512,
      "status": "active",
      "activated_at": "2026-02-10T12:00:05Z",
      "created_at": "2026-02-10T12:00:00Z",
      "updated_at": "2026-02-10T12:00:05Z"
    }
  ],
  "verification_history": [
    {
      "id": "018f0000-0000-7000-8000-000000000031",
      "event_kind": "account_verified",
      "method": "email_link",
      "source": "registration",
      "verified_at": "2026-01-15T10:00:00Z",
      "created_at": "2026-01-15T10:00:00Z"
    }
  ],
  "notification_preferences": [
    {
      "notification_type": "event_published",
      "email_enabled": true,
      "consented_at": "2026-01-15T09:50:00Z",
      "created_at": "2026-01-15T09:50:00Z",
      "updated_at": "2026-01-15T09:50:00Z"
    }
  ],
  "event_participations": [
    {
      "id": "018f0000-0000-7000-8000-000000000041",
      "event": { "id": "3f2e0000-0000-4000-8000-000000000001", "title": "FCAJ Meetup #12" },
      "participation_type": "attendee",
      "status": "registered",
      "registered_at": "2026-03-01T08:00:00Z",
      "cancelled_at": null,
      "created_at": "2026-03-01T08:00:00Z",
      "updated_at": "2026-03-01T08:00:00Z"
    }
  ],
  "attendee_applications": [
    {
      "id": "018f0000-0000-7000-8000-000000000051",
      "participation_id": "018f0000-0000-7000-8000-000000000041",
      "event": { "id": "3f2e0000-0000-4000-8000-000000000001", "title": "FCAJ Meetup #12" },
      "reason": "Interested in Cloud Native",
      "source_type": "direct",
      "source_speaker_submission_id": null,
      "submitted_at": "2026-03-01T08:00:00Z",
      "waitlisted_at": null,
      "promoted_at": null,
      "reviewed_at": "2026-03-02T10:00:00Z",
      "review_note": "Welcome!",
      "created_at": "2026-03-01T08:00:00Z",
      "updated_at": "2026-03-02T10:00:00Z"
    }
  ],
  "extra_slot_allocations": [
    {
      "id": "018f0000-0000-7000-8000-000000000061",
      "participation_id": "018f0000-0000-7000-8000-000000000041",
      "event": { "id": "3f2e0000-0000-4000-8000-000000000001", "title": "FCAJ Meetup #12" },
      "status": "consumed",
      "fifo_override": false,
      "created_at": "2026-03-05T09:00:00Z",
      "consumed_at": "2026-03-10T18:00:00Z",
      "released_at": null,
      "updated_at": "2026-03-10T18:00:00Z"
    }
  ],
  "speaker_submissions": [
    {
      "id": "018f0000-0000-7000-8000-000000000071",
      "participation_id": "018f0000-0000-7000-8000-000000000070",
      "event": { "id": "3f2e0000-0000-4000-8000-000000000002", "title": "FCAJ Meetup #13" },
      "status": "approved",
      "participation_type": "speaker",
      "topic_title": "Intro to Rust + SeaORM",
      "topic_description": "Hands-on walkthrough of Loco and SeaORM 2.0",
      "speaker_bio": "Backend Engineer",
      "tags": ["rust", "seaorm"],
      "estimated_duration_minutes": 30,
      "notes_to_admin": "Can bring my own HDMI adapter",
      "submitted_at": "2026-02-20T10:00:00Z",
      "reviewed_at": "2026-03-10T12:00:00Z",
      "review_note": "Approved for Track 1",
      "session_starts_at": "2026-03-15T14:00:00Z",
      "session_ends_at": "2026-03-15T14:30:00Z",
      "session_room": "Hall A",
      "display_order": 1,
      "speaker_share_slides": true,
      "admin_share_slides_approved": true,
      "created_at": "2026-02-20T10:00:00Z",
      "updated_at": "2026-03-10T12:00:00Z"
    }
  ],
  "speaker_submission_files": [
    {
      "id": "018f0000-0000-7000-8000-000000000081",
      "submission_id": "018f0000-0000-7000-8000-000000000071",
      "original_filename": "slides.pdf",
      "file_kind": "slides",
      "content_type": "application/pdf",
      "declared_size_bytes": 2048000,
      "size_bytes": 2048000,
      "status": "active",
      "completed_at": "2026-03-14T10:00:05Z",
      "created_at": "2026-03-14T10:00:00Z",
      "updated_at": "2026-03-14T10:00:05Z"
    }
  ],
  "speaker_submission_fallbacks": [
    {
      "id": "018f0000-0000-7000-8000-000000000091",
      "submission_id": "018f0000-0000-7000-8000-000000000072",
      "event": { "id": "3f2e0000-0000-4000-8000-000000000003", "title": "FCAJ Meetup #14" },
      "attendee_reason": "Still love to attend as participant if CFP is full",
      "intent_status": "activated",
      "outcome_reason": null,
      "activated_participation_id": "018f0000-0000-7000-8000-000000000092",
      "requested_at": "2026-03-20T10:00:00Z",
      "resolved_at": "2026-04-01T10:00:00Z",
      "created_at": "2026-03-20T10:00:00Z",
      "updated_at": "2026-04-01T10:00:00Z"
    }
  ],
  "event_tickets": [
    {
      "id": "018f0000-0000-7000-8000-000000000101",
      "participation_id": "018f0000-0000-7000-8000-000000000041",
      "event": { "id": "3f2e0000-0000-4000-8000-000000000001", "title": "FCAJ Meetup #12" },
      "participation_type": "attendee",
      "issued_at": "2026-03-02T10:00:00Z",
      "created_at": "2026-03-02T10:00:00Z",
      "updated_at": "2026-03-02T10:00:00Z"
    }
  ],
  "event_check_ins": [
    {
      "id": "018f0000-0000-7000-8000-000000000111",
      "ticket_id": "018f0000-0000-7000-8000-000000000101",
      "event": { "id": "3f2e0000-0000-4000-8000-000000000001", "title": "FCAJ Meetup #12" },
      "method": "qr",
      "checked_in_at": "2026-03-15T13:45:00Z",
      "created_at": "2026-03-15T13:45:00Z",
      "updated_at": "2026-03-15T13:45:00Z"
    }
  ],
  "event_feedbacks": [
    {
      "id": "018f0000-0000-7000-8000-000000000121",
      "event": { "id": "3f2e0000-0000-4000-8000-000000000001", "title": "FCAJ Meetup #12" },
      "overall_rating": 5,
      "comment": "Great event!",
      "created_at": "2026-03-15T17:00:00Z",
      "updated_at": "2026-03-15T17:00:00Z"
    }
  ],
  "speaker_session_feedbacks": [
    {
      "id": "018f0000-0000-7000-8000-000000000131",
      "submission": { "id": "018f0000-0000-7000-8000-000000000099", "topic_title": "Kubernetes Networking" },
      "event": { "id": "3f2e0000-0000-4000-8000-000000000001", "title": "FCAJ Meetup #12" },
      "rating": 5,
      "comment": "Excellent presentation",
      "created_at": "2026-03-15T17:05:00Z",
      "updated_at": "2026-03-15T17:05:00Z"
    }
  ]
}
```

### 3.3. `SEC-18` hardening on `API-01` (`POST /api/v1/auth/register`)

- **External behavior:** Unchanged `202 Accepted` with identical response body in all cases (new account, existing verified, existing suspended, reclaimed squatter). Zero information leakage.
- **Internal behavior change:** When `find_by_email_for_update` returns a row matching all reclaim preconditions (see §2.2), the stale row is updated in place instead of silently returning `Ok(None)`. A new verification email is enqueued for the reclaimed row.
- **New settings (`config/{development,test,production}.yaml`):**
  ```yaml
  auth:
    squatting_reclaim_hours: 48  # 1..=720
  ```

---

## 4. Frontend UX contract

1. **Data Export Section (`frontend/src/pages/me/AccountPage.tsx`):**
   - Add a `"Dữ liệu cá nhân"` section below the existing notification preferences section ([`AccountPage.tsx:338-365`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/pages/me/AccountPage.tsx#L338-L365)).
   - Render a `Card` with:
     - Heading: **"Tải dữ liệu cá nhân"**
     - Description: *"Tải về toàn bộ dữ liệu cá nhân của bạn trên nền tảng theo quy định Nghị định 13/2023/NĐ-CP. File JSON bao gồm thông tin tài khoản, lịch sử tham gia sự kiện, bài nộp diễn giả, phản hồi, và các tùy chọn thông báo."*
     - `Button` variant `"outline"`: **"Tải dữ liệu (JSON)"** (`Download` icon).
   - On click, open a confirmation `Modal`:
     - Title: **"Xác nhận tải dữ liệu cá nhân"**
     - Body: *"Nhập mật khẩu hiện tại để xác nhận."*
     - Password input field (`type="password"`, `autoComplete="current-password"`).
     - Confirm button: **"Xác nhận và tải"**
   - On confirm: `POST /api/v1/me/data-export` with Bearer auth via `fetch`, read response as `Blob`, create `URL.createObjectURL`, trigger download via hidden `<a>` element, then `URL.revokeObjectURL`.
   - Error mapping (`frontend/src/lib/errors.ts`):
     - `export_cooldown_active` → *"Bạn chỉ có thể tải dữ liệu mỗi giờ một lần. Vui lòng thử lại sau {retry_after} phút."*
     - `invalid_credentials` → reuses existing Vietnamese invalid-credentials / password-lockout copy (`"Mật khẩu hiện tại không đúng hoặc tài khoản đang tạm khóa."`).
   - **Zero inline `style={{}}` attributes.** All styling via CSS classes in `frontend/src/styles/global.css`.

---

## 5. File and interface map

| File | Planned change |
|---|---|
| `migration/src/m20261118_*_add_user_last_data_export_at.rs` & `migration/src/lib.rs` | Add nullable `users.last_data_export_at TIMESTAMPTZ` column; register in `Migrator`. |
| `deploy/nginx/nginx.conf.template` | Add `zone=auth` location block for `= /api/v1/me/data-export`. |
| `src/models/_entities/{users,prelude,mod}.rs` | Regenerate SeaORM entities to include `last_data_export_at`. |
| `src/settings.rs` & `config/{development,test,production}.yaml` | Add `DataExportSettings { cooldown_minutes: 60 }` and `AuthSettings.squatting_reclaim_hours: 48` (boot-validated). |
| `src/errors.rs` | Add `ExportCooldownActive { retry_after_seconds: i64 }` variant (`429 export_cooldown_active`). |
| `src/services/data_export.rs` (new, exported in `src/services/mod.rs`) | Implement `export_personal_data` with active+verified check (`403 email_not_verified`), `SEC-02` `InvalidCredentials` check outside locks, `REPEATABLE READ READ ONLY` transaction, 14-table owner-scoped queries, `BL-06` redaction, `to_regclass`-guarded Wave 3/4/5 tables, and schema-versioned JSON builder. |
| `src/services/identity.rs` | Refactor `register_in_tx` to use `begin_locking_tx`, `find_by_email_for_update`, and SEC-18 squatting reclaim logic (clearing stale verification tokens/lockouts and bumping `token_version` + `email_verification_generation`). |
| `src/models/users.rs` | Add `Model::find_by_email_for_update` (`SELECT ... FOR UPDATE`). |
| `src/controllers/me.rs` | Add `POST /me/data-export` route calling `data_export::export_personal_data`. |
| `src/views/data_export.rs` (new, exported in `src/views/mod.rs`) | Define `DataExportView` (schema-versioned JSON struct) and all `BL-06`-redacted sub-views matching `src/models/_entities/*.rs`. |
| `tests/requests/data_export.rs` (new) & `tests/requests/mod.rs` | Integration tests for `API-166` covering verified-account gating, `SEC-02` password confirmation/lockout (`401 invalid_credentials`), cooldown, redaction, and `to_regclass` guards. |
| `tests/requests/auth.rs` | Add SEC-18 squatting reclaim tests covering reclaim preconditions, token/lockout scrub + `token_version` bump, never-unsuspend, and `begin_locking_tx` timeout. |
| `frontend/src/pages/me/AccountPage.tsx` | Add `"Dữ liệu cá nhân"` section with password-confirmed download flow. |
| `frontend/src/lib/errors.ts` | Add `export_cooldown_active` error message. |
| `frontend/src/styles/global.css` | Add any card/section styles needed (zero inline `style`). |

---

## 6. Implementation tasks

### Task 1: Schema migration, settings, `AppError`, SEC-18 reclaim in `register_in_tx`, and `find_by_email_for_update`

**Files:**
- Create: `migration/src/m20261118_*_add_user_last_data_export_at.rs`, `tests/requests/data_export.rs`
- Modify: `migration/src/lib.rs`, `src/models/_entities/*`, `src/models/users.rs`, `src/models/mod.rs`, `src/settings.rs`, `config/{development,test,production}.yaml`, `src/errors.rs`, `src/services/identity.rs`, `tests/requests/auth.rs`, `tests/requests/mod.rs`

- [ ] **Step 1: Write failing tests** covering:
  - `Model::find_by_email_for_update` acquires a row lock (concurrent test with two transactions).
  - SEC-18 reclaim preconditions & squatter hygiene:
    - Reclaims stale unverified `active` row (`email_verified_at IS NULL AND email_ownership_verified_at IS NULL`, zero `event_participations`, `email_verification_requested_at < 48h ago`): returns `Some(AuthEmailArgs)` with incremented `generation`, and DB row has updated `name`, `password`, bumped `token_version`, cleared `email_verification_token = NULL`, `email_verification_sent_at = NULL`, `failed_login_attempts = 0`, `locked_until = NULL`, and reset `notification_preferences`.
    - Does NOT reclaim verified row (`email_verified_at IS NOT NULL`): returns `Ok(None)`.
    - Does NOT reclaim suspended row (`status = 'suspended'`): returns `Ok(None)`.
    - Does NOT reclaim row with `event_participations`: returns `Ok(None)`.
    - Does NOT reclaim recently registered row (`email_verification_requested_at < 48h`): returns `Ok(None)`.
    - Does NOT reclaim row with `email_ownership_verified_at IS NOT NULL`: returns `Ok(None)`.
  - `register_in_tx` uses `begin_locking_tx` (verify via `SET LOCAL lock_timeout` behavior: a blocked concurrent transaction times out within ~3s).
  - New registration (email not in DB) still works identically (`Some(AuthEmailArgs)`).
  - Race condition: two concurrent `register_in_tx` calls for the same new email—one succeeds, the other returns `Ok(None)`.
- [ ] **Step 2: Generate migration, regenerate entities, add settings, implement `find_by_email_for_update`, refactor `register_in_tx` with SEC-18 reclaim.**
- [ ] **Step 3: Run `cargo test --test mod requests::auth` and `cargo test --test mod migration`** and verify green.

### Task 2: Data export service (`API-166`), views, controller, and Nginx `zone=auth`

**Files:**
- Create: `src/services/data_export.rs`, `src/views/data_export.rs`, `tests/requests/data_export.rs`
- Modify: `src/services/mod.rs`, `src/views/mod.rs`, `src/controllers/me.rs`, `deploy/nginx/nginx.conf.template`, `tests/requests/mod.rs`

- [ ] **Step 1: Write failing integration tests (`tests/requests/data_export.rs`)** verifying:
  - Valid password on active, email-verified user → `200 OK` with `Content-Disposition: attachment`, `Cache-Control: no-store`, `X-Content-Type-Options: nosniff`, correct `schema_version: 1`.
  - JSON payload contains all 14 table sections with exact live column mappings (`user_avatars.size_bytes`, `speaker_submissions.topic_title`, `speaker_submission_files.original_filename`, `speaker_submission_fallbacks.intent_status`, `event_tickets.issued_at`, `event_feedbacks.overall_rating`, `attendee_applications.source_speaker_submission_id` resolved to UUID, etc.).
  - **Redaction assertions:**
    - Zero occurrences of internal BIGINT `id` / FK values (search response body for known numeric IDs).
    - Zero occurrences of `password`, `api_key`, `reset_token`, `email_verification_token`, `magic_link_token`, `ticket_code`, `token_version`, `object_key`, `online_url`.
    - Zero occurrences of Admin actor IDs/UUIDs or override reasons (`reviewed_by`, `promoted_by`, `promotion_override_reason`, `approval_override_reason`, `granted_by`, `grant_reason`, `revoked_by`, `revoked_reason`, `fifo_override_reason`, `checked_in_by`, `actor_user_id`, `account_verification_audits.reason`).
    - `account.id` is a UUID (the user's `pid`), not a BIGINT.
  - Wrong password → `401 invalid_credentials` + `failed_login_attempts` incremented; locked account (`locked_until > now()`) → `401 invalid_credentials` without running Argon2 (`SEC-02` indistinguishable lockout).
  - Unverified user (`email_verified_at IS NULL`) → `403 email_not_verified` (preventing unverified `SEC-18` squatters from exporting).
  - Suspended user → `403 account_suspended`.
  - Cooldown active → `429 export_cooldown_active` with `retry_after` in body and `Retry-After` header.
  - Second export within 1 hour → `429`.
  - Export after 1 hour → `200` again.
  - `to_regclass`-guarded table missing → export succeeds with that section omitted or as empty array.
- [ ] **Step 2: Implement `data_export::export_personal_data`, views, controller route, and Nginx location block.**
- [ ] **Step 3: Run `cargo test --test mod requests::data_export`** and verify green.

### Task 3: Frontend data export section on AccountPage

**Files:**
- Modify: `frontend/src/pages/me/AccountPage.tsx`, `frontend/src/lib/errors.ts`, `frontend/src/styles/global.css`

- [ ] **Step 1: Consult `modern-web-guidance` skill first, then write failing Vitest tests** covering:
  - `AccountPage` renders `"Tải dữ liệu cá nhân"` section with download button.
  - Clicking button opens password confirmation modal.
  - Submitting correct password triggers `fetch POST /api/v1/me/data-export` and initiates blob download.
  - `export_cooldown_active` error renders Vietnamese cooldown message with minutes remaining.
  - `invalid_credentials` error renders Vietnamese invalid-password / lockout error message.
  - Zero `style={{}}` attributes in the component.
- [ ] **Step 2: Implement data export section, modal, blob download, and error handling.**
- [ ] **Step 3: Run full verification gates:**
  - `cargo fmt --all -- --check`
  - `cargo clippy --all-targets -- -D warnings`
  - `cargo test`
  - `npm.cmd --prefix frontend run lint`
  - `npm.cmd --prefix frontend test`
  - `npm.cmd --prefix frontend run build`

---

## 7. Completion criteria & review questions for user

Before authorizing implementation, please confirm if these defaults look right:

1. **Active, verified member + password-confirmed JSON export (`API-166`):** Requires an `active`, email-verified account (`403 email_not_verified` otherwise) plus `current_password` (`401 invalid_credentials` on mismatch or active lockout per `SEC-02`), runs in a `REPEATABLE READ READ ONLY` snapshot, and returns a single JSON attachment with a `1/hour` per-user cooldown. Strips all internal BIGINT IDs, secrets, `ticket_code`s, `object_key`s, `online_url`s, and Admin actor/override data per `BL-06`/`API3`. Confirm?
2. **SEC-18 squatting reclaim on `API-01`:** `register_in_tx` reclaims stale unverified `active`-only accounts after 48 hours (`email_verified_at IS NULL AND email_ownership_verified_at IS NULL`, zero `event_participations`), overwriting `name` + `password` + `notification_preferences` in place while scrubbing stale verification tokens/lockouts and bumping `token_version` + `email_verification_generation`. Suspended/deactivated accounts and rows with any event participation are **never** touched. The response remains `202 Accepted` in all cases. Confirm the 48-hour threshold?
3. **JSON (not ZIP) format:** A single UTF-8 JSON file without ZIP compression keeps the implementation minimal and zero-new-crate. For the data volumes of a single-community meetup platform, metadata export is sufficient; binary files (slides/avatars) remain downloadable via their existing dedicated endpoints. Confirm?
