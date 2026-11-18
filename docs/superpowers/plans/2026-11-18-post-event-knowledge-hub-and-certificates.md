# Post-Event Knowledge Hub and Verifiable Certificates Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `install.ps1`, or `docs/superpowers/2026-11-17-feature-recommendations.md` during planning.

**Goal:** Turn `completed` (and live `published`) FCAJ events into a permanent community learning archive—with organizer event recaps, event & per-session video replay links, workshop/demo repository links—and issue append-only, QR-verifiable, no-show-proof Attendance and Speaker Certificates that students and speakers can print/save as PDF (`@media print`) or share for public verification without exposing PII.

**Architecture:**
1. **Post-Event Knowledge Hub (`API-123`, `API-124`, plus `API-15`, `API-16`, `API-73`, and Wave 3 `API-105` extensions):** Add nullable `recap_markdown` (`1..=10_000` trimmed chars) and `recording_url` (`https://`, `<= 500` chars) to `events`, plus `recording_url`, `repo_url`, and `resources_locked_by_admin` to `speaker_submissions` (`NOT VALID` + `VALIDATE CONSTRAINT` POSIX `^https://[^[:space:]]+$`). Preserve `API-32`'s immutability of core event schedule/capacity on `completed` events by exposing dedicated resource `PATCH` endpoints: `API-123` (`PATCH /api/v1/admin/events/{event_id}/recap`) for Admins and `API-124` (`PATCH /api/v1/me/speaker-submissions/{id}/resources`) for `approved` speakers, backed by full Admin edit/clear/lock moderation on `API-73`. Render recaps via Wave 2's zero-HTML `SafeMarkdown` and render video/repo links as external `rel="noopener noreferrer"` buttons—100% compliant with `config/production.yaml` CSP (`style-src 'self'`, no `frame-src` iframes).
2. **Append-Only, No-Show-Proof Certificates (`event_certificates`, `API-125`, `API-126`):** Create `event_certificates` (`ON DELETE RESTRICT` to `events`, `event_participations`, and `users`, hardened with `REVOKE UPDATE, DELETE ON event_certificates FROM app_runtime;` in `deploy/postgres/harden.sql`) storing an 80-bit OS CSPRNG unambiguous Crockford Base32 `certificate_code` (`FCAJ-XXXX-XXXX-XXXX-XXXX`, `24` chars) and immutable issuance snapshots (`recipient_name_snapshot`, `event_title_snapshot`, `topic_title_snapshot`). Mint or retrieve certificates idempotently via `POST /api/v1/me/participations/{participation_id}/certificate` (`API-125`) under `events FOR SHARE` → `event_participations FOR UPDATE` → `users FOR SHARE`, strictly requiring `event.status == 'completed'`, `BL-06` owner-only isolation (`404` otherwise), and **verified `event_check_ins` attendance** for `attendee/registered` (`403 attendance_not_verified` for no-shows) or `speaker/approved` for speakers. Verify certificates publicly at `GET /api/v1/certificates/{certificate_code}` (`API-126`, throttled by Nginx `zone=auth` rate limiting) returning zero `user_id`, `email`, or `participation_id` PII, paired with a zero-inline-style `@media print` A4 landscape certificate view (`qrcode.react`).

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17, `rand` 0.9 (`OsRng`), React 19, TypeScript, Vite, `qrcode.react` 4.2, Vitest, and Testing Library. Zero new Rust crates, zero new npm packages, zero new background workers or cron jobs.

**Spec:** Wave 4 **Finding 27** (`Post-Event Knowledge Hub: Session Video Recordings, Demo Repo Links, Event Recap & Verifiable Attendance / Speaker Certificates`). Assigned new API IDs: **`API-123..126`** (plus additive fields on `API-14/30` `EventSummaryView`, `API-15/31/32/34/35` `EventView`, `API-16` `PublicProgramItemView`, `API-18/19` `RegistrationView`, `API-21..25/74` `SpeakerSubmissionView`, `API-38..41/73` `AdminSpeakerSubmissionView`, and Wave 3 `API-105` `SpeakerPortfolioTalkView`). Baseline references: `AGENTS.md`, `.claude/skills/loco/SKILL.md`, `.claude/skills/loco/doctrine.md`, `docs/superpowers/plans/2026-11-17-event-agenda-and-slide-sharing.md` (`ADR-022`), `docs/superpowers/plans/2026-11-17-event-banners-and-safe-markdown.md` (`SafeMarkdown`), `config/production.yaml`, `deploy/postgres/harden.sql`, and `deploy/nginx/nginx.conf.template`. All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md` (and consult `.agents/skills/modern-web-guidance/SKILL.md` at the start of frontend UI implementation).
- **“Generate, then edit.”** Generate scaffolding via `cargo loco generate migration add_knowledge_hub_and_certificates` and `cargo loco generate controller certificates --api`, register the migration at `// inject-above` in `migration/src/lib.rs`, run `cargo loco db migrate` and `cargo loco db entities` so `src/models/_entities/{events,speaker_submissions,event_certificates,prelude,mod}.rs` are regenerated cleanly—**never** hand-edit files under `src/models/_entities/`, and never edit already-applied migrations.
- **“Use the batteries.”** Add zero Rust crates and zero npm packages. Reuse `rand::rngs::OsRng` (`Cargo.toml:51`), `ValidJson`, `https_required`, `double_option`, `CurrentUser`, `RequireAdmin`, `begin_locking_tx`, `qrcode.react` (`QRCodeSVG`, `frontend/package.json:18`), and Wave 2's `SafeMarkdown` (`2026-11-17-event-banners-and-safe-markdown.md`). Do **not** add server-side headless Chromium or PDF-generation crates (`printpdf`, `wkhtmltopdf`, `typst`); native browser `@media print` (`Save as PDF`) produces crisp vector Vietnamese typography + SVG QR codes with zero server memory/CPU DoS surface.
- **“Fat model, slim controller.”** Keep `certificate_code` CSPRNG generation, Crockford Base32 normalization, `ON CONFLICT DO NOTHING` issuance, and public verification joins on `src/models/event_certificates.rs`; keep pure eligibility predicates in `src/authz/policies.rs`; keep multi-model resource/recap orchestration in `src/services/{events,speaker_submissions}.rs`; keep HTTP controllers thin.
- **Raw SQL migration & DB privilege hardening:**
  1. Start `MigrationTrait::up` with `SET LOCAL lock_timeout = '5s';` (no manual `BEGIN`/`COMMIT`) and add `CHECK` constraints on existing tables using `NOT VALID` followed immediately by `VALIDATE CONSTRAINT`.
  2. Enforce append-only immutability on `event_certificates` in `deploy/postgres/harden.sql` (`GRANT SELECT, INSERT ON event_certificates TO app_runtime; REVOKE UPDATE, DELETE ON event_certificates FROM app_runtime; GRANT USAGE, SELECT ON SEQUENCE event_certificates_id_seq TO app_runtime;`) and assert `UPDATE`/`DELETE` denial in `tests/queue/db_roles.rs`.
  3. Truncate `event_certificates::Entity` in child-first FK order inside `App::truncate` (`src/app.rs:173`, before `event_participations`, `events`, and `users`).
  4. `ON DELETE RESTRICT` on `event_certificates.{event_id, participation_id, user_id}` is 100% compatible with `API-33` (`events::delete`) because `API-33` hard-deletes **only** `draft` events (`src/services/events.rs:510`), whereas certificates are minted **exclusively** for `completed` events.
- **Hard security, privacy & domain invariants (CRITICAL):**
  1. **Strict no-show-proof attendance gate (`API-125`):** An `attendee` participation (`part.status == 'registered'`) on a `completed` event is eligible for a certificate **if and only if** a staff-verified `event_check_ins` row exists for `(event.id, actor.id)`. Registered attendees without a check-in row receive **`403 attendance_not_verified`**—no-shows **never** receive attendance certificates. Approved speakers (`part.participation_type == 'speaker' && part.status == 'approved'`) on `completed` events receive speaker certificates carrying `topic_title_snapshot` from `speaker_submissions` (supporting remote/hybrid speakers without requiring a door scan).
  2. **`BL-06` owner-only isolation on `/me/*` (`API-124` & `API-125`):** Accessing or minting via `/api/v1/me/participations/{participation_id}/certificate` or `/api/v1/me/speaker-submissions/{id}/resources` for a row not owned by `actor.id` MUST return `404 not_found`—even if the caller is an active `Admin` (checked before acquiring exclusive row locks).
  3. **Zero PII leakage & `Q45(b)` suspension non-enumeration on `API-126`:** `GET /api/v1/certificates/{certificate_code}` MUST NOT return `user_id` (neither `BIGINT` nor user `pid`), `email`, `participation_id`, `ticket_code`, or `events.online_url`. If the certificate code is malformed, unknown, or belongs to a `suspended` account (`users.status != 'active'`), `API-126` returns an indistinguishable `404 not_found`.
  4. **80-bit CSPRNG entropy + Nginx edge throttling on `API-126`:** `certificate_code` encodes 10 bytes (`80 bits`, `2^80 ≈ 1.21 × 10^24` keyspace) from `OsRng` in unambiguous uppercase Crockford Base32 (`FCAJ-XXXX-XXXX-XXXX-XXXX`), making brute-force guessing computationally infeasible, and `deploy/nginx/nginx.conf.template` additionally throttles `location /api/v1/certificates/` with `limit_req zone=auth burst=${PROXY_AUTH_BURST} nodelay;` (`10 r/min`, `burst=5`).
  5. **Public replay URL vs. private `online_url` separation & speaker URL moderation (`API-123`, `API-124`, `API-73`):** `events.recording_url` and `speaker_submissions.{recording_url, repo_url}` are public `https://` archive links (enforced at DB POSIX regex, Rust `validator::url` + `https_required`, and SPA `toSafeHttpsHref`), completely separate from `events.online_url` (which remains gated by `policies::can_view_online_url`). Unlike binary `PDF`/`PPTX` files hosted on FCAJ's S3 bucket (`ADR-022`), vetted `approved` speakers' external `https://` links publish immediately on `published | completed` events while Admins retain full edit, clear (`null`), and lock (`resources_locked_by_admin = true`) authority via `API-73`.
  6. **Strict CSP compliance (`style-src 'self'`, `script-src 'self'`, zero `frame-src`):** Never embed third-party YouTube/Vimeo `<iframe>`s, never use `dangerouslySetInnerHTML`, and **never** use JSX `style={{ ... }}` attributes. All certificate layout and `@media print` rules live in `frontend/src/components/certificates/certificates.css`.
- Future verification commands before completion: `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-18. Recheck before implementation.

| Existing file | Relevant current behavior |
|---|---|
| `src/services/events.rs` (`update`, lines 338–353) & `src/controllers/admin_events.rs` | `events::update` (`API-32`) rejects any mutation once `event.status` is `completed` or `cancelled` (`if !matches!(g.status, EventStatus::Draft \| EventStatus::Published)`). `events` has no `recap_markdown` or `recording_url` columns. |
| `src/views/events.rs` (lines 68–208) & `frontend/src/types/api.ts` (lines 172–238) | `EventView` and `EventSummaryView` expose schedule, capacity, and `viewer.participation` (`type`, `status`, `effective_status`, `registration_id`, `submission_id`, `waitlist_position`), without `participation_id`, `checked_in`, `recap_markdown`, or `recording_url`. In TS, `EventView extends EventSummaryView`. |
| `src/models/speaker_submissions.rs`, `src/services/speaker_submissions.rs` (`update_owner_slide_sharing` lines 1767–1848; `admin_update_schedule_and_sharing` lines 1855–2078) | Wave 1 `m20261802` already added session schedule & two-party slide-sharing columns. Notably, `admin_update_schedule_and_sharing` (`API-73`) **already allows** `EventStatus::Completed` when `!patch.has_schedule_fields()` (`lines 1957–1963`), making `API-73` a natural home for post-event Admin moderation of `recording_url`, `repo_url`, and `resources_locked_by_admin`. |
| `src/views/speaker_submissions.rs` (lines 253–280, 563–575, 662–735) | Defines `SpeakerSubmissionView`, `AdminSpeakerSubmissionView`, `AdminSpeakerSubmissionSummaryView`, and `PublicProgramItemView`. **Note:** unit test `owner_speaker_submission_view_exposes_participation_id_and_exact_keys` (`line 662`) asserts the exact sorted key list of `SpeakerSubmissionView` and constructs literal `events::Model` / `speaker_submissions::Model` structs. |
| `src/models/event_tickets.rs` (lines 106–112, 270–323) & `src/models/event_check_ins.rs` (lines 358–500) | `generate_random_ticket_code` uses `rand::rngs::OsRng.try_fill_bytes(&mut [0u8; 10])` (80-bit CSPRNG), and `issue_with_generator_in_tx` uses `INSERT ... ON CONFLICT DO NOTHING RETURNING id` so unique-code retries never abort an open PostgreSQL transaction. `event_check_ins` records staff-verified attendance per `(event_id, user_id)`. |
| `src/views/registrations.rs` (lines 89–167) & `frontend/src/pages/me/MyParticipationsPage.tsx` (lines 380–790) | `RegistrationView.id` is `event_participations.pid`, and `SpeakerSubmissionView.participation_id` is `event_participations.pid` (already used for `/me/participations/:participationId/ticket`). `RegistrationView` does not yet expose `checked_in_at`, so `MyParticipationsPage.tsx` cannot yet tell whether a completed `registered` attendee row was checked in or a no-show. |
| `frontend/src/pages/me/MyTicketPage.tsx` & `frontend/src/components/tickets/{EventTicket.tsx,tickets.css}` | Demonstrates the repo's idiomatic `QRCodeSVG` (`qrcode.react@4.2.0`), external CSS (`tickets.css`), and `AbortController` + account-switch state clearing (`ownerId !== userId`) patterns. |
| `config/production.yaml` (line 53), `deploy/postgres/harden.sql`, `deploy/nginx/nginx.conf.template` | Enforces `style-src 'self'; script-src 'self'; img-src 'self' blob:` (no `frame-src`), revokes `UPDATE, DELETE` on append-only audit tables for `app_runtime`, and defines Nginx `zone=auth` (`10r/m`, `burst=5`) and `zone=api` (`300r/m`). |

### Proposed product defaults (for user review)

1. **Assigned API numbering (`API-123..126`):** Contiguous in Wave 4 (`Findings 23–30`, `API-113..130`): `API-123` (`PATCH /api/v1/admin/events/{event_id}/recap`), `API-124` (`PATCH /api/v1/me/speaker-submissions/{id}/resources`), `API-125` (`POST /api/v1/me/participations/{participation_id}/certificate`), and `API-126` (`GET /api/v1/certificates/{certificate_code}`). Recheck the live API registry immediately before implementation.
2. **Moderation model for speaker-submitted `recording_url` & `repo_url` (`API-124` + `API-73`):**
   - Because `recording_url` and `repo_url` are external `https://` links (never FCAJ-hosted binaries as in `ADR-022` and never embedded iframes) and are restricted strictly to already-approved speakers (`part.status == 'approved'`) on `published | completed` events, valid `https://` links saved by the speaker via `API-124` appear immediately on `API-16` (`PublicProgramItemView`, when speaker `users.status == 'active'`) and Wave 3 `API-105` (`SpeakerPortfolioTalkView`)—enabling speakers to share workshop starter repos before/during a session and replay links right after.
   - Organizers retain complete moderation control via `API-73` (`PATCH /api/v1/admin/speaker-submissions/{id}/schedule`), which allows any active Admin to set, edit, or clear (`null`) `recording_url` and `repo_url` on `published | completed` events **and** toggle `resources_locked_by_admin: bool` to freeze speaker edits (`403 speaker_resources_locked` on `API-124`) if a link ever has to be removed for policy reasons.
3. **Immutable snapshot semantics on `event_certificates`:** At first mint (`API-125`), `recipient_name_snapshot`, `event_title_snapshot`, and `topic_title_snapshot` (for speakers) are frozen permanently inside `event_certificates` (`REVOKE UPDATE, DELETE`). Subsequent profile name edits do not retroactively alter already-issued certificates—matching academic/professional credential standards while satisfying append-only DB hardening.
4. **Cross-wave standalone compatibility (`SafeMarkdown`, `API-91`, `API-105`, `ts-rs`, Wave 4 peers):**
   - If Wave 2 Plan 7 (`SafeMarkdown.tsx`) is already merged when implementing this plan, import `SafeMarkdown` directly; if this plan is implemented first, include the shared zero-HTML `SafeMarkdown` component (`frontend/src/lib/safeMarkdown.ts` + `frontend/src/components/ui/SafeMarkdown.tsx`) per Plan 7 §4.1 so `recap_markdown` never falls back to unsafe HTML.
   - If Wave 2 Plan 9 (`API-91` event clone) is present, cloned `draft` events initialize `recap_markdown = None` and `recording_url = None`.
   - If Wave 3 Plan 16 (`ts-rs` + `React.lazy`) or Wave 4 Plan 30 (`createBrowserRouter` `appRoutes`) is present, add `#[derive(ts_rs::TS)]` / `#[ts(export)]` to the new certificate view structs and register `MyCertificatePage` and `CertificateVerifyPage` as lazy route entries inside `appRoutes`.
   - If Wave 3 Plan 18 (`API-105` `/api/v1/speakers/{speaker_id}`) is present, include `recording_url` and `repo_url` on `SpeakerPortfolioTalkView`.
   - If Wave 4 Plan 23 (`co_organizer`) or Plan 28 (`http_rate_limits`) is present, event-assigned `co_organizer`s may also invoke `API-123` / `API-73` resource moderation for their event (never `check_in_staff`), and `API-126` may additionally apply an `ip_hmac:<hex32>:certificate_verify` (`30/min`, `burst 10`) app-layer bucket alongside Nginx `zone=auth`.

---

## 2. Database migration, hardening & backend domain contracts

### 2.1. Additive migration (`migration/src/mYYYYMMDD_HHMMSS_add_knowledge_hub_and_certificates.rs`)

Generate via `cargo loco generate migration add_knowledge_hub_and_certificates` and register at `// inject-above` in `migration/src/lib.rs`:

```sql
SET LOCAL lock_timeout = '5s';

-- 1. Post-event recap & recording URL on events
ALTER TABLE events
  ADD COLUMN recap_markdown TEXT,
  ADD COLUMN recording_url VARCHAR(500);

ALTER TABLE events
  ADD CONSTRAINT ck_events_recap_markdown_len CHECK (
    recap_markdown IS NULL OR char_length(btrim(recap_markdown)) BETWEEN 1 AND 10000
  ) NOT VALID,
  ADD CONSTRAINT ck_events_recording_url CHECK (
    recording_url IS NULL OR (
      char_length(btrim(recording_url)) BETWEEN 9 AND 500
      AND recording_url ~* '^https://[^[:space:]]+$'
    )
  ) NOT VALID;

ALTER TABLE events VALIDATE CONSTRAINT ck_events_recap_markdown_len;
ALTER TABLE events VALIDATE CONSTRAINT ck_events_recording_url;

-- 2. Per-session video recording, demo/workshop repo link & Admin moderation lock on speaker_submissions
ALTER TABLE speaker_submissions
  ADD COLUMN recording_url VARCHAR(500),
  ADD COLUMN repo_url VARCHAR(500),
  ADD COLUMN resources_locked_by_admin BOOLEAN NOT NULL DEFAULT false;

ALTER TABLE speaker_submissions
  ADD CONSTRAINT ck_speaker_submissions_recording_url CHECK (
    recording_url IS NULL OR (
      char_length(btrim(recording_url)) BETWEEN 9 AND 500
      AND recording_url ~* '^https://[^[:space:]]+$'
    )
  ) NOT VALID,
  ADD CONSTRAINT ck_speaker_submissions_repo_url CHECK (
    repo_url IS NULL OR (
      char_length(btrim(repo_url)) BETWEEN 9 AND 500
      AND repo_url ~* '^https://[^[:space:]]+$'
    )
  ) NOT VALID;

ALTER TABLE speaker_submissions VALIDATE CONSTRAINT ck_speaker_submissions_recording_url;
ALTER TABLE speaker_submissions VALIDATE CONSTRAINT ck_speaker_submissions_repo_url;

-- 3. Append-only, no-show-proof attendance & speaker certificates
CREATE TABLE event_certificates (
  id                      BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid                     UUID NOT NULL,
  certificate_code        VARCHAR(24) NOT NULL,
  event_id                BIGINT NOT NULL REFERENCES events(id) ON DELETE RESTRICT,
  participation_id        BIGINT NOT NULL REFERENCES event_participations(id) ON DELETE RESTRICT,
  user_id                 BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  role_kind               VARCHAR(16) NOT NULL,
  recipient_name_snapshot VARCHAR(120) NOT NULL,
  event_title_snapshot    VARCHAR(200) NOT NULL,
  topic_title_snapshot    VARCHAR(200),
  issued_at               TIMESTAMPTZ NOT NULL DEFAULT now(),
  created_at              TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_event_certificates_pid UNIQUE (pid),
  CONSTRAINT uq_event_certificates_code UNIQUE (certificate_code),
  CONSTRAINT uq_event_certificates_participation UNIQUE (participation_id),
  CONSTRAINT uq_event_certificates_event_user UNIQUE (event_id, user_id),
  CONSTRAINT ck_event_certificates_code_format CHECK (
    certificate_code ~ '^FCAJ-[0-9A-HJ-KM-NP-TV-Z]{4}-[0-9A-HJ-KM-NP-TV-Z]{4}-[0-9A-HJ-KM-NP-TV-Z]{4}-[0-9A-HJ-KM-NP-TV-Z]{4}$'
  ),
  CONSTRAINT ck_event_certificates_role_kind CHECK (
    role_kind IN ('attendee', 'speaker')
  ),
  CONSTRAINT ck_event_certificates_snapshots CHECK (
    char_length(btrim(recipient_name_snapshot)) BETWEEN 1 AND 120
    AND char_length(btrim(event_title_snapshot)) BETWEEN 1 AND 200
    AND (
      (role_kind = 'attendee' AND topic_title_snapshot IS NULL)
      OR (
        role_kind = 'speaker'
        AND topic_title_snapshot IS NOT NULL
        AND char_length(btrim(topic_title_snapshot)) BETWEEN 1 AND 200
      )
    )
  )
);

CREATE INDEX ix_event_certificates_user_issued
  ON event_certificates (user_id, issued_at DESC, id DESC);
```

- **Index coverage note:** `uq_event_certificates_code` indexes `certificate_code` for `O(log N)` public verification (`API-126`); `uq_event_certificates_participation` indexes `participation_id` for owner lookup (`API-125`); `uq_event_certificates_event_user` leads with `event_id` (covering the `events(id)` FK); and `ix_event_certificates_user_issued` covers the `users(id)` FK and user-level queries.
- **`down()` (disposable dev/test DBs only):** `SET LOCAL lock_timeout = '5s';`, `DROP TABLE IF EXISTS event_certificates;`, drop constraints & columns on `speaker_submissions`, and drop constraints & columns on `events`.
- **Database role hardening (`deploy/postgres/harden.sql`):**
  ```sql
  -- Wave 4 Finding 27: issued certificates are append-only verifiable credentials.
  GRANT SELECT, INSERT ON event_certificates TO app_runtime;
  REVOKE UPDATE, DELETE ON event_certificates FROM app_runtime;
  GRANT USAGE, SELECT ON SEQUENCE event_certificates_id_seq TO app_runtime;
  ```
- **Truncation order (`src/app.rs` `App::truncate`):** Add `truncate_table(&ctx.db, event_certificates::Entity).await?;` at the top of `App::truncate` right beside `event_check_ins::Entity` and `event_tickets::Entity`, strictly before `event_participations`, `events`, and `users`.
- **Typed `AppError` variants & constraint mappings (`src/errors.rs`):**
  - `AppError::AttendanceNotVerified` → `403 Forbidden`, `code = "attendance_not_verified"`, `"Chưa ghi nhận điểm danh tại sự kiện nên không thể cấp chứng nhận tham dự."`
  - `AppError::SpeakerResourcesLocked` → `403 Forbidden`, `code = "speaker_resources_locked"`, `"Liên kết tài nguyên của phiên này hiện do Ban tổ chức quản lý."`
  - `AppError::EventNotCompleted { status: String }` → `409 Conflict`, `code = "event_not_completed"`, `"Chứng nhận chỉ được cấp sau khi sự kiện đã hoàn tất."`, `errors = { "event_status": status }`
  - `AppError::CertificateIneligible { reason: &'static str }` → `409 Conflict`, `code = "certificate_ineligible"`, `"Lượt tham gia này không đủ điều kiện cấp chứng nhận."`, `errors = { "reason": reason }` (`"registration_not_confirmed"` | `"submission_not_approved"`)
  - Register `ck_events_recap_markdown_len`, `ck_events_recording_url`, `ck_speaker_submissions_recording_url`, `ck_speaker_submissions_repo_url`, and `ck_event_certificates_*` in `CONSTRAINT_ERRORS` as defense-in-depth mappings.

### 2.2. 80-bit OS CSPRNG Crockford Base32 `certificate_code` & normalization (`src/models/event_certificates.rs`)

- **Unambiguous Crockford Base32 alphabet (`32 = 2^5` chars, excluding `I`, `L`, `O`, `U`):**
  ```rust
  pub const CROCKFORD_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
  pub const CERTIFICATE_PREFIX: &str = "FCAJ-";
  pub const CERTIFICATE_CODE_LEN: usize = 24; // "FCAJ-XXXX-XXXX-XXXX-XXXX"
  pub const MAX_RAW_CERTIFICATE_CODE_BYTES: usize = 64;
  pub const MAX_CERTIFICATE_CODE_ATTEMPTS: usize = 5;
  ```
- **Zero-modulo-bias generation (`generate_random_certificate_code`):**
  - Acquire `[u8; 10]` (`80 bits`, matching `event_tickets::generate_random_ticket_code`) via `OsRng.try_fill_bytes(&mut bytes)` (returning `AppError::Internal` if OS entropy fails; never falling back to non-CSPRNG sources).
  - Encode the two 40-bit halves (`bytes[0..5]` and `bytes[5..10]`) into eight 5-bit indices each (`16` symbols total, `32^16 = 2^80` exact bijection) and format as `FCAJ-XXXX-XXXX-XXXX-XXXX` (`24` ASCII bytes, matching `ck_event_certificates_code_format`).
- **Case-insensitive, hyphen/space/OCR-tolerant normalization (`normalize_certificate_code`):**
  - Reject `raw.len() > MAX_RAW_CERTIFICATE_CODE_BYTES || !raw.is_ascii()`.
  - Trim ASCII whitespace, strip `' '` and `'-'`, uppercase ASCII bytes, strip optional leading `"FCAJ"` prefix, map Crockford visual lookalikes (`b'I' | b'L' => b'1'`, `b'O' => b'0'`), reject `b'U'` or any byte outside `CROCKFORD_ALPHABET`, require exactly `16` symbols, and format canonical `FCAJ-XXXX-XXXX-XXXX-XXXX`.
  - On `API-126`, any `Err` from `normalize_certificate_code` maps to `AppError::NotFound` (`404 not_found`) so malformed guesses are indistinguishable from unknown codes.

### 2.3. Event recap & recording domain contract (`API-123`, `src/services/events.rs`)

- Add constants on `src/models/events.rs`:
  - `pub const RECAP_MARKDOWN_MAX_LENGTH: usize = 10_000;`
  - `pub const RECORDING_URL_MAX_LENGTH: usize = 500;`
- Add `EventRecapPatch { pub recap_markdown: Option<Option<String>>, pub recording_url: Option<Option<String>> }` and `events::update_recap(ctx, actor, pid, patch)`:
  - Reject empty patch (`recap_markdown.is_none() && recording_url.is_none()`) with `400 validation_failed` (`field: "body"`, `code: "at_least_one_field_required"`).
  - Inside `begin_locking_tx(&ctx.db)`, call `lock_and_guard(&tx, actor, pid)` (`events FOR UPDATE` → `users FOR SHARE` verifying active `Admin`).
  - Require `matches!(g.status, EventStatus::Published | EventStatus::Completed)`; return `409 invalid_state_transition` (`from: g.status, to: g.status.as_str()`) for `Draft` or `Cancelled` events.
  - Validate `recap_markdown` (`Some(Some(s))` → `1..=10_000` Unicode scalar chars) and `recording_url` (`Some(Some(u))` → `9..=500` chars, valid URL, `https://` prefix normalized lowercase, `!u.chars().any(char::is_whitespace)`).
  - Persist via `ActiveModel::update(&tx)` **without** incrementing `schedule_revision` or emitting `event.schedule_changed` notifications.

### 2.4. Speaker session resources & Admin moderation contract (`API-124` & `API-73`, `src/services/speaker_submissions.rs`)

- Add constants on `src/models/speaker_submissions.rs`:
  - `pub const RESOURCE_URL_MAX_LENGTH: usize = 500;`
- **Speaker owner update (`API-124`, `speaker_submissions::update_owner_resources`):**
  - Accepts `SpeakerResourcesPatch { pub recording_url: Option<Option<String>>, pub repo_url: Option<Option<String>> }` (at least one `Some(...)` required else `400 at_least_one_field_required`).
  - Pre-check `submission_pid` and `policies::can_view_own_participation(actor.id, part_pre.user_id)` (`404 not_found` for non-owners, including Admins, per `BL-06`).
  - Under `begin_locking_tx(&ctx.db)` in global lock order: `events FOR SHARE` → `event_participations FOR SHARE` → `speaker_submissions FOR UPDATE` → `users FOR SHARE` (`actor.id`, verifying `AccountStatus::Active`).
  - Event status: `Draft` → `404 not_found`; `Cancelled` → `409 event_not_open_for_speaker_applications { reason: "cancelled" }`; `Published | Completed` → allowed.
  - Participation status: require `part.participation_type == "speaker" && part.status == "approved"` (otherwise `409 submission_not_approved`).
  - Moderation lock: if `sub.resources_locked_by_admin` is `true`, return `403 speaker_resources_locked` (`AppError::SpeakerResourcesLocked`).
  - Validate URLs (`9..=500` chars, `validator::url`, `https_required`, no whitespace, canonical lowercase `https://`), update `speaker_submissions`, commit, and return `SpeakerSubmissionView`.
- **Admin moderation override (`API-73`, `speaker_submissions::admin_update_schedule_and_sharing`):**
  - Extend `AdminScheduleAndSharingPatch` with:
    - `pub recording_url: Option<Option<String>>`
    - `pub repo_url: Option<Option<String>>`
    - `pub resources_locked_by_admin: Option<bool>`
  - Keep `AdminScheduleAndSharingPatch::has_schedule_fields()` checking **only** `session_starts_at`, `session_ends_at`, `session_room`, and `display_order`. Consequently, on `EventStatus::Completed` (`src/services/speaker_submissions.rs:1957`), Admins can freely set, edit, or clear `recording_url` / `repo_url` and toggle `resources_locked_by_admin` while session timestamps remain immutable!
  - Note: unlike binary slide-file approval (`admin_share_slides_approved`, which forbids self-approval per `Q41`/`ADR-022`), an active Admin who is also an `approved` speaker **may** set or clear `recording_url` / `repo_url` on their own talk (since any `approved` speaker already has `API-124` permission when unlocked).
- **Public visibility gate (`API-16` `events::public_program`):**
  - Populate `recording_url` and `repo_url` on `PublicProgramItemView` **only** when `matches!(event_status, EventStatus::Published | EventStatus::Completed)` (returning `None` on `Cancelled` events, matching `shared_slide: None` on cancelled events).

### 2.5. Transactional certificate mint-or-get (`API-125`, `src/models/event_certificates.rs` & `src/authz/policies.rs`)

- Pure policy helpers in `src/authz/policies.rs`:
  - `can_mint_attendee_certificate(actor_status, event_status, participation_status, has_verified_check_in) -> Result<(), AppError>`
  - `can_mint_speaker_certificate(actor_status, event_status, participation_status) -> Result<(), AppError>`
- `event_certificates::Model::mint_or_get_for_owner(db, actor, actor_token_version, participation_pid)` (with testable `mint_or_get_with_generator` variant mirroring `event_tickets::Model::issue_with_generator_in_tx`):
  1. Look up `part_pre` by `Pid == participation_pid` (`NotFound` if missing). Enforce `policies::can_view_own_participation(actor.id, part_pre.user_id)` immediately (`NotFound` if `part_pre.user_id != actor.id`).
  2. Begin `tx = begin_locking_tx(db).await?` (`SET LOCAL lock_timeout = '3s'`).
  3. Lock in strict global lock order (`docs/SYSTEM_DESIGN.md` §5.6):
     - `event = events::Entity::find_by_id(part_pre.event_id).lock_shared().one(&tx)` (`NotFound` if missing or `status == "draft"`).
     - `part = event_participations::Entity::find_by_id(part_pre.id).lock_exclusive().one(&tx)` (`NotFound` if missing or `part.user_id != actor.id`).
     - If `part.participation_type == "speaker"`: `sub = speaker_submissions::Entity::find().filter(ParticipationId.eq(part.id)).lock_shared().one(&tx)`.
     - `user = users::Model::find_by_id_for_share(&tx, actor.id)` (`Unauthorized` if missing or `user.token_version != actor_token_version`; `AccountSuspended` if `user.account_status()? != AccountStatus::Active`).
  4. Verify `event.status_enum()? == EventStatus::Completed` (`Published | Cancelled` → `Err(AppError::EventNotCompleted { status: event.status })`).
  5. **Idempotent fast-return:** If `existing = Self::find_by_participation_id(&tx, part.id).await?` is `Some(cert)`, commit `tx` and return `Ok(MintCertificateOutcome { certificate: cert, event, created: false })` (`200 OK`).
  6. **Eligibility & attendance verification:**
     - `"attendee"`:
       - If `part.status != "registered"` → `Err(AppError::CertificateIneligible { reason: "registration_not_confirmed" })` (`409`).
       - Check `has_check_in = event_check_ins::Entity::find().filter(EventId.eq(event.id)).filter(UserId.eq(actor.id)).one(&tx).await?.is_some()`.
       - If `!has_check_in` → `Err(AppError::AttendanceNotVerified)` (**`403 attendance_not_verified`**).
       - `role_kind = "attendee"`, `topic_title_snapshot = None`.
     - `"speaker"`:
       - If `part.status != "approved"` → `Err(AppError::CertificateIneligible { reason: "submission_not_approved" })` (`409`).
       - Extract `sub` (`AppError::Internal` if missing) → `role_kind = "speaker"`, `topic_title_snapshot = Some(sub.topic_title)`.
  7. **Snapshot & collision-safe insert:**
     - `recipient_name_snapshot`: `user.name.trim().chars().take(120).collect::<String>()` (`AppError::Internal` if empty).
     - `event_title_snapshot`: `event.title.clone()`.
     - Loop `0..MAX_CERTIFICATE_CODE_ATTEMPTS`: generate `code = generate_code()?`, execute `INSERT INTO event_certificates (pid, certificate_code, event_id, participation_id, user_id, role_kind, recipient_name_snapshot, event_title_snapshot, topic_title_snapshot, issued_at, created_at) VALUES ($1..$9, now(), now()) ON CONFLICT DO NOTHING RETURNING id`.
     - If `Some(row)` returned: load `Entity::find_by_id(id).one(&tx)`, commit `tx`, return `created = true` (`201 Created`).
     - If `None` returned (unique conflict): re-query `Self::find_by_participation_id(&tx, part.id)`; if `Some(existing)` (concurrent request won), commit `tx` and return `created = false` (`200 OK`); otherwise retry with a fresh CSPRNG `certificate_code`.

### 2.6. Public verification & Nginx rate limiting (`API-126`, `src/models/event_certificates.rs` & `deploy/nginx/nginx.conf.template`)

- `event_certificates::Model::verify_public_by_code(db, raw_code)`:
  1. `let canonical = normalize_certificate_code(raw_code).map_err(|_| AppError::NotFound)?;`
  2. Single read-only joined query across `event_certificates`, `events`, and `users`:
     - Require `event_certificates.certificate_code == canonical`
     - Require `events.status == "completed"`
     - Require `users.status == "active"` (`Q45(b)` — if recipient account is suspended, return `AppError::NotFound`, never `403 account_suspended`).
  3. Return `(cert, event)` projected into `CertificatePublicView` (zero `user_id`, zero `email`, zero `participation_id`).
- **Nginx edge rate limiting (`deploy/nginx/nginx.conf.template`):**
  Add right above `location /api/` (`line 120`), reusing existing `zone=auth` (`${PROXY_AUTH_RATE}` = `10r/m`, `burst=${PROXY_AUTH_BURST}` = `5`) identically to `location = /api/v1/me/password` (`lines 101–106`, requiring zero new environment variables in `deploy/docker-compose.prod.yml` or `.env.prod.example`):
  ```nginx
  # Public certificate verification (API-126): throttle code enumeration to auth rate (10 r/min,
  # burst 5) on top of 80-bit OS CSPRNG Crockford Base32 certificate codes.
  location /api/v1/certificates/ {
      limit_req zone=auth burst=${PROXY_AUTH_BURST} nodelay;
      error_page 429 = @rate_limited;
      include /etc/nginx/snippets/api-headers.conf;
      proxy_pass http://api_upstream;
  }
  ```

---

## 3. HTTP API contracts (`API-123..126` + additive DTO extensions)

All four new endpoints emit `Cache-Control: no-store`.

### 3.1. Endpoint summary

| ID | Method & Path | Actor | Purpose |
|---|---|---|---|
| **`API-123`** | `PATCH /api/v1/admin/events/{event_id}/recap` | `RequireAdmin` | Set, update, or clear `recap_markdown` (`1..=10_000` chars) and/or `recording_url` (`https://`, `<= 500` chars) on `published` or `completed` events. |
| **`API-124`** | `PATCH /api/v1/me/speaker-submissions/{id}/resources` | `CurrentUser` (Owner `BL-06`) | Set, update, or clear `recording_url` and/or `repo_url` (`https://`, `<= 500` chars) on own `approved` talk for `published` or `completed` events (unless `resources_locked_by_admin`). |
| **`API-125`** | `POST /api/v1/me/participations/{participation_id}/certificate` | `CurrentUser` (Owner `BL-06`) | Idempotently mint (`201 Created`) or fetch (`200 OK`) an append-only `event_certificates` credential for a `completed` event (`attendee/registered` **with** `event_check_ins`, or `speaker/approved`). |
| **`API-126`** | `GET /api/v1/certificates/{certificate_code}` | Public (Unauthenticated) | Verify a certificate code (case/hyphen/space-tolerant) and return PII-free `CertificatePublicView`. |

### 3.2. `API-123` — `PATCH /api/v1/admin/events/{event_id}/recap`

- **Request body (`#[serde(deny_unknown_fields)]`, `double_option` clearable via `null` or `""`):**
  ```json
  {
    "recap_markdown": "### Tổng kết sự kiện\n\nCảm ơn **120 thành viên FCAJ** đã tham gia thảo luận về Rust và Cloud Native.\n\n- Tài liệu đã mở tải tại tab Chương trình\n- Hẹn gặp lại tại kỳ chia sẻ tiếp theo!",
    "recording_url": "https://www.youtube.com/watch?v=dQw4w9WgXcQ"
  }
  ```
- **Response `200 OK`:** `AdminEventView` (including `recap_markdown`, `recording_url`, `has_recap`, `has_recording`).
- **Errors:** `400 validation_failed` (`at_least_one_field_required`, `length`, `url`, `https_required`, `contains_nul`), `401`, `403`, `404 not_found`, `409 invalid_state_transition` (when `draft` or `cancelled`).

### 3.3. `API-124` — `PATCH /api/v1/me/speaker-submissions/{id}/resources` (and `API-73` Admin override)

- **`API-124` Request body (`#[serde(deny_unknown_fields)]`, `double_option` clearable via `null` or `""`):**
  ```json
  {
    "recording_url": "https://www.youtube.com/watch?v=sessionReplay123",
    "repo_url": "https://github.com/fcaj-dn/tokio-workshop-demo"
  }
  ```
- **`API-124` Response `200 OK`:** `SpeakerSubmissionView` (extended with `recording_url`, `repo_url`, `resources_locked_by_admin`).
- **`API-124` Errors:** `400 validation_failed` (`at_least_one_field_required`, `length`, `url`, `https_required`), `403 speaker_resources_locked` (when locked by Admin), `404 not_found` (`BL-06` non-owner, unknown ID, or `draft` event), `409 event_not_open_for_speaker_applications` (`cancelled` event), `409 submission_not_approved` (`pending`/`rejected`/`withdrawn`).
- **`API-73` (`PATCH /api/v1/admin/speaker-submissions/{id}/schedule`) additive request fields:**
  - `recording_url?: string | null`
  - `repo_url?: string | null`
  - `resources_locked_by_admin?: boolean`

### 3.4. `API-125` — `POST /api/v1/me/participations/{participation_id}/certificate`

- **Request body:** Empty body (no JSON payload required).
- **Response `201 Created` (first mint, with `Location: /api/v1/certificates/{certificate_code}`) or `200 OK` (idempotent repeat call) — `CertificateOwnerView`:**
  ```json
  {
    "id": "01933c90-1234-7000-8000-000000000042",
    "participation_id": "6f8a0000-0000-4000-8000-000000000088",
    "certificate_code": "FCAJ-7K9M-2P4Q-8R3T-5VWX",
    "role_kind": "speaker",
    "recipient_name": "Nguyễn Văn An",
    "event_id": "3f2e0000-0000-4000-8000-000000000001",
    "event_title": "FCAJ Sharing #12 — Cloud & Rust",
    "event_starts_at": "2026-11-10T01:30:00Z",
    "event_ends_at": "2026-11-10T05:00:00Z",
    "event_timezone": "Asia/Ho_Chi_Minh",
    "topic_title": "Kiến trúc Rust bất đồng bộ với Tokio",
    "issued_at": "2026-11-10T06:15:00Z"
  }
  ```
- **Errors:**
  - `401 unauthorized` / `403 account_suspended` / `403 email_not_verified`
  - `404 not_found` (`BL-06`: malformed UUID, unknown participation, `draft` event, or owned by another user—even for Admins!)
  - `409 event_not_completed` (`event.status` is `published` or `cancelled`; `errors.event_status`)
  - `409 certificate_ineligible` (`attendee` status != `registered`, or `speaker` status != `approved`)
  - `403 attendance_not_verified` (`attendee/registered` on a `completed` event **without** an `event_check_ins` row)

### 3.5. `API-126` — `GET /api/v1/certificates/{certificate_code}`

- **Auth:** Public (unauthenticated).
- **Response `200 OK` (`CertificatePublicView`):**
  ```json
  {
    "certificate_code": "FCAJ-7K9M-2P4Q-8R3T-5VWX",
    "role_kind": "attendee",
    "recipient_name": "Trần Thị Minh",
    "event_id": "3f2e0000-0000-4000-8000-000000000001",
    "event_title": "FCAJ Sharing #12 — Cloud & Rust",
    "event_starts_at": "2026-11-10T01:30:00Z",
    "event_ends_at": "2026-11-10T05:00:00Z",
    "event_timezone": "Asia/Ho_Chi_Minh",
    "topic_title": null,
    "issued_at": "2026-11-10T06:20:00Z"
  }
  ```
  *(Strictly **zero** `id`, `participation_id`, `user_id`, `email`, `ticket_code`, or `online_url`!)*
- **Errors:** `404 not_found` (malformed code, unknown code, or suspended recipient account), `429 rate_limited` (Nginx `zone=auth` edge throttle).

### 3.6. Additive fields on existing views

1. **`EventSummaryView` (`API-14`, `API-30`):**
   - `has_recap: bool` (`event.recap_markdown.is_some()`)
   - `has_recording: bool` (`event.recording_url.is_some()`)
   *(Keeps list payloads lightweight by omitting `recap_markdown` text while allowing discovery cards on `completed` events to render `"Có tổng kết"` / `"Có video"` badges, preserving `EventView extends EventSummaryView` in TypeScript!)*
2. **`EventView` (`API-15`, `AdminEventView` `API-31/32/34/35/123`):**
   - `has_recap: bool`
   - `has_recording: bool`
   - `recap_markdown: Option<String>`
   - `recording_url: Option<String>`
   - On `ViewerParticipationView`: add `participation_id: Uuid` and `checked_in: bool` (1 indexed lookup on `event_check_ins` for `(event.id, actor.id)` inside `events::get_for_viewer` at `src/services/events.rs:850` when `viewer` has an active participation), enabling a direct 1-click **"Xem chứng nhận"** button in `EventDetailPage.tsx`'s sidebar on `completed` events.
3. **`PublicProgramItemView` (`API-16`):**
   - `recording_url: Option<String>` (present when `event.status IN ('published', 'completed')`, `null` on `cancelled`)
   - `repo_url: Option<String>` (present when `event.status IN ('published', 'completed')`, `null` on `cancelled`)
4. **`SpeakerSubmissionView` (`API-21..25`, `API-74`, `API-124`), `AdminSpeakerSubmissionView` (`API-39..41`, `API-73`), & `AdminSpeakerSubmissionSummaryView` (`API-38`):**
   - Add `recording_url: Option<String>`, `repo_url: Option<String>`, and `resources_locked_by_admin: bool` to `SpeakerSubmissionView` and `AdminSpeakerSubmissionView` (and `has_resources: bool` to `AdminSpeakerSubmissionSummaryView`).
   - Update unit test `owner_speaker_submission_view_exposes_participation_id_and_exact_keys` in `src/views/speaker_submissions.rs:662`.
5. **`RegistrationView` (`API-17..20`, `API-65`):**
   - Add `checked_in_at: Option<String>` on `RegistrationView` and `checked_in_at: Option<DateTimeWithTimeZone>` on `MyApplicationRow` (`src/services/participation.rs`), batch-loaded in 1 query via `event_check_ins` for `(event_ids, actor.id)` in `participation::list_mine_with_applications` (`src/services/participation.rs:1300`) and single-row loaded in `participation::get_mine_with_application` (`line 1399`, zero N+1), plus update the direct `RegistrationView::new(...)` callers in `src/controllers/registrations.rs` (`register` on `API-17` line 99 passing `None`, and `cancel` on `API-20` line 148 passing the `(event.id, current.actor.id)` check-in timestamp if any), so `MyParticipationsPage.tsx` accurately distinguishes certificate-eligible checked-in attendees from no-shows on `completed` events.
6. **Wave 3 `API-105` `SpeakerPortfolioTalkView` (cross-wave integration):**
   - Include `recording_url: Option<String>` and `repo_url: Option<String>` on each portfolio talk item so `/speakers/:speakerId` links directly to session replays and demo repositories.

---

## 4. Frontend UX, `@media print` & CSP contracts

All external URLs pass through a shared `toSafeHttpsHref(raw: string | null | undefined): string | null` helper (`new URL(trimmed).protocol === 'https:'`) and render as `<a href={safeHref} target="_blank" rel="noopener noreferrer">`. Zero `<iframe>`, zero `dangerouslySetInnerHTML`, zero inline `style={{ ... }}`.

1. **Public Event Knowledge Hub (`EventDetailPage.tsx` & `ProgramTab.tsx`):**
   - On `EventDetailPage.tsx` (`overview` tab): when `event.recap_markdown` or `event.recording_url` is present, render a prominent **`"Tổng kết & Tài liệu sau sự kiện"`** `<Card>` above `"Giới thiệu sự kiện"`:
     - External button `"Xem video ghi hình sự kiện"` (`Video` + `ExternalLink` icon) when `safeRecordingUrl` is non-null.
     - `<SafeMarkdown content={event.recap_markdown} />` when `recap_markdown` is non-null.
   - Replace the bare `completed` info banner (`EventDetailPage.tsx:421-423`) with a richer contextual notice when recap/recording or session resources exist (`"Sự kiện đã kết thúc — Xem bản tổng kết, video ghi hình và tài nguyên các phiên bên dưới."`).
   - In `EventDetailPage.tsx` sidebar (`Tham gia sự kiện`): when `event.status === 'completed'` and `participation` satisfies `(participation.type === 'attendee' && participation.status === 'registered' && participation.checked_in) || (participation.type === 'speaker' && participation.status === 'approved')`, render a primary **"Xem / Tải chứng nhận"** `<Link to={`/me/participations/${encodeURIComponent(participation.participation_id)}/certificate`}>`.
   - On `ProgramTab.tsx`: alongside `shared_slide` (`lines 180–200`), render a `.program-resources-bar` whenever `safeSessionRecordingUrl` or `safeRepoUrl` is non-null, with accessible outline link buttons `"Xem video phiên"` and `"Mã nguồn / Demo"` (`rel="noopener noreferrer" target="_blank"`).
   - On `EventCard.tsx` (`EventsDiscoveryPage.tsx`): when `event.status === 'completed'` and `(event.has_recap || event.has_recording)`, display a subtle `<Badge tone="outline">Có tổng kết / Video</Badge>`.

2. **Speaker Resource Editor & Certificate CTA (`MySubmissionDetailPage.tsx` & `MyParticipationsPage.tsx`):**
   - On `MySubmissionDetailPage.tsx`:
     - When `submission.status === 'approved'` and `submission.event.status === 'completed'`, render **"Xem / In chứng nhận diễn giả"** (`Award` icon) in the top action bar next to `"Xem vé"`.
     - When `submission.status === 'approved'` and `(submission.event.status === 'published' || submission.event.status === 'completed')`, render a **`"Tài nguyên phiên trình bày (Video & Mã nguồn)"`** `<Card>` with `recording_url` and `repo_url` `https://` inputs + `"Lưu liên kết"` / `"Xóa liên kết"` buttons calling `API-124` (or a read-only info alert when `submission.resources_locked_by_admin === true`).
   - On `MyParticipationsPage.tsx`:
     - **Registrations tab:** When `reg.status === 'registered' && reg.event.status === 'completed'`:
       - If `Boolean(reg.checked_in_at)`: render **"Chứng nhận tham dự"** (`Award` icon) linking to `/me/participations/${encodeURIComponent(reg.id)}/certificate`.
       - If `!reg.checked_in_at`: render a muted `<Badge tone="outline">Chưa ghi nhận điểm danh</Badge>` (never misleading no-shows with a broken CTA).
     - **Submissions tab:** When `sub.status === 'approved' && sub.event.status === 'completed'`, render **"Chứng nhận diễn giả"** linking to `/me/participations/${encodeURIComponent(sub.participation_id)}/certificate`.

3. **Admin Recap & Session Resource Moderation (`AdminEventDetailPage.tsx` & `AdminSubmissionDetailPage.tsx`):**
   - On `AdminEventDetailPage.tsx`: when `event.status === 'published' || event.status === 'completed'`, render a **`"Tổng kết & Video ghi hình (Knowledge Hub)"`** card/tab with `recording_url` input, explicit security helper text (*"Hiển thị công khai cho mọi khách truy cập — tuyệt đối không dán link phòng họp Zoom/Meet nội bộ vào đây"*), `recap_markdown` textarea (`<= 10,000` chars) with **`Soạn thảo` / `Xem trước`** (`SafeMarkdown`) tabs, and `"Lưu tổng kết"` / `"Xóa tổng kết"` actions calling `API-123`.
   - On `AdminSubmissionDetailPage.tsx`: when `submission.status === 'approved'` and `(submission.event.status === 'published' || submission.event.status === 'completed')`, add **Moderation of Session Links (`recording_url`, `repo_url`, `resources_locked_by_admin`)** calling `API-73`—remaining active on `completed` events even while session schedule timestamps are locked.

4. **Printable Owner Certificate Page (`/me/participations/:participationId/certificate` — `MyCertificatePage.tsx`) & Public Verification Page (`/certificates/:code` & `/certificates` — `CertificateVerifyPage.tsx`):**
   - Register routes in `frontend/src/App.tsx`:
     - `<Route path="/me/participations/:participationId/certificate" element={<RequireAuth><MyCertificatePage /></RequireAuth>} />`
     - `<Route path="/certificates" element={<CertificateVerifyPage />} />`
     - `<Route path="/certificates/:code" element={<CertificateVerifyPage />} />`
   - `MyCertificatePage.tsx`: mirrors `MyTicketPage.tsx`'s `AbortController` + `ownerId === userId` safety on logout/account switch, calls `POST /api/v1/me/participations/${encodeURIComponent(participationId)}/certificate` (`API-125`), and renders:
     - Top `.certificate-actions-bar` (hidden in `@media print`): `"← Quay lại Tham gia của tôi"`, **"In / Lưu PDF"** (`window.print()`), **"Sao chép liên kết xác thực"** (`${window.location.origin}/certificates/${certificate.certificate_code}`), and `"Mở trang xác thực công khai"`.
     - Shared `<CertificateDocument certificate={certificate} verificationUrl={verificationUrl} />` with FCAJ wordmark, credential title (`CHỨNG NHẬN THAM DỰ` vs `CHỨNG NHẬN DIỄN GIẢ`), recipient name, event title, talk `topic_title` (for speakers), formatted `Asia/Ho_Chi_Minh` event date & issuance timestamp, monospace `certificate_code`, and `<QRCodeSVG value={verificationUrl} size={132} level="M" marginSize={2} bgColor="#FFFFFF" fgColor="#000000" className="certificate-qr-svg" />`.
     - Dedicated Vietnamese state cards for `403 attendance_not_verified` (*"Chưa thể cấp chứng nhận tham dự vì hệ thống chưa ghi nhận lượt điểm danh tại sự kiện"*), `409 event_not_completed` (*"Chứng nhận sẽ mở sau khi sự kiện hoàn tất"*), and `404`.
   - `CertificateVerifyPage.tsx`: allows pasting/typing a code on `/certificates` or opening `/certificates/:code` directly via QR scan, calls `GET /api/v1/certificates/${encodeURIComponent(code)}` (`API-126`), displays an explicit **`"Chứng nhận hợp lệ — Đã xác thực từ hệ thống FCAJ"`** banner + `<CertificateDocument />` + link to `/events/:eventId` on `200 OK`, or a clear invalid/unfound alert on `404`.
   - **CSP-safe print stylesheet (`frontend/src/components/certificates/certificates.css`):**
     - Zero inline `style={{}}` anywhere.
     - `@page { size: A4 landscape; margin: 12mm; }`
     - `@media print` hides `.app-header`, `.app-footer`, `.certificate-actions-bar`, `.certificate-verify-search`, and `.certificate-status-banner`; forces `#ffffff` paper background and `#0a0a0a` ink tokens (immune to dark mode); sets `print-color-adjust: exact; -webkit-print-color-adjust: exact;` and `break-inside: avoid;` on `.certificate-sheet`.

---

## 5. File and interface map

Paths below are planned changes, not edits made during planning.

| Action | Path | Responsibility |
|---|---|---|
| Create | `migration/src/mYYYYMMDD_HHMMSS_add_knowledge_hub_and_certificates.rs` | Additive `events` & `speaker_submissions` columns + `NOT VALID`/`VALIDATE` `CHECK`s + `event_certificates` table & indexes. |
| Modify | `migration/src/lib.rs`, `deploy/postgres/harden.sql`, `src/app.rs`, `deploy/nginx/nginx.conf.template`, `deploy/monitoring/queries.sql` | Register migration; `REVOKE UPDATE, DELETE ON event_certificates FROM app_runtime;`; child-first `App::truncate` + route wiring; Nginx `zone=auth` rate limit on `/api/v1/certificates/`; certificate reconciliation query. |
| Modify / Regenerate | `src/models/_entities/{events,speaker_submissions,event_certificates,prelude,mod}.rs` | Regenerated via `cargo loco db entities` (never hand-edited). |
| Create | `src/models/event_certificates.rs` (exported in `src/models/mod.rs`) | 80-bit `OsRng` Crockford Base32 generator, tolerant `normalize_certificate_code`, transactional `mint_or_get_for_owner` (`API-125`), and `verify_public_by_code` (`API-126`). |
| Modify | `src/models/{events,speaker_submissions}.rs`, `src/authz/policies.rs`, `src/errors.rs`, `src/extractors/valid_json.rs` | Length/URL constants, pure certificate & resource policies, `AppError` variants (`AttendanceNotVerified`, `SpeakerResourcesLocked`, `EventNotCompleted`, `CertificateIneligible`), and `single_line_nonempty_double_option` / `multi_line_nonempty_double_option` helpers (if not already added by Wave 3 Plan 18). |
| Modify | `src/services/{events,speaker_submissions,participation}.rs` (+ `src/services/speakers.rs` if Plan 18 present) | Add `events::update_recap` (`API-123`) & viewer `checked_in` + `participation_id` lookup in `events::get_for_viewer` (`src/services/events.rs:850`); add `speaker_submissions::update_owner_resources` (`API-124`), extend `API-73` Admin moderation, expose resources on `events::public_program` (`API-16`), and extend `MyApplicationRow` + batch-load `checked_in_at` in `participation::{list_mine_with_applications,get_mine_with_application}` (`src/services/participation.rs:1300, 1399`). |
| Create / Modify | `src/controllers/certificates.rs` (new), `src/controllers/{admin_events,speaker_submissions,admin_speaker_submissions,registrations}.rs` | Wire `API-125` & `API-126` in `certificates.rs`, `API-123` in `admin_events.rs`, `API-124` in `speaker_submissions.rs`, resource moderation fields on `API-73` in `admin_speaker_submissions.rs`, and `RegistrationView::new(...)` callers on `API-17` (`line 99`) & `API-20` (`line 148`) in `registrations.rs`. |
| Create / Modify | `src/views/certificates.rs` (new, exported in `src/views/mod.rs`), `src/views/{events,speaker_submissions,registrations}.rs` | Define `CertificatePublicView` & `CertificateOwnerView`; extend `EventSummaryView`, `EventView`, `ViewerParticipationView`, `PublicProgramItemView`, `SpeakerSubmissionView` (+ update exact-keys test at `line 662`), `AdminSpeakerSubmissionView`, and `RegistrationView`. |
| Create / Modify | `frontend/src/types/api.ts`, `frontend/src/lib/certificatesApi.ts` (new), `frontend/src/lib/safeUrl.ts` (new), `frontend/src/components/ui/SafeMarkdown.tsx` *(reuse from Wave 2 Plan 7 or create shared)* | TypeScript DTOs, API helpers (`updateAdminEventRecap`, `updateMySubmissionResources`, `mintOrGetMyCertificate`, `verifyPublicCertificate`), `toSafeHttpsHref`, and `SafeMarkdown`. |
| Create | `frontend/src/components/certificates/{CertificateDocument.tsx,certificates.css}`, `frontend/src/pages/me/MyCertificatePage.tsx`, `frontend/src/pages/public/CertificateVerifyPage.tsx` | Printable A4 landscape certificate component (`QRCodeSVG` + zero inline styles + `@media print`), owner certificate screen, and public verification screen. |
| Modify | `frontend/src/App.tsx`, `frontend/src/components/events/{ProgramTab,EventCard}.tsx`, `frontend/src/pages/public/EventDetailPage.tsx`, `frontend/src/pages/me/{MyParticipationsPage,MySubmissionDetailPage}.tsx`, `frontend/src/pages/admin/{AdminEventDetailPage,AdminSubmissionDetailPage}.tsx` | Register routes; render recap/recording card, per-session video/repo pills, speaker resource form, Admin recap/moderation panels, and certificate CTAs. |
| Create / Modify | `tests/migration/tc_mig_knowledge_certificates.rs`, `tests/queue/db_roles.rs`, `tests/requests/knowledge_hub_and_certificates.rs`, `frontend/src/components/__tests__/KnowledgeHubAndCertificates.test.tsx` | End-to-end migration, DB privilege, policy, race/idempotency, privacy, CSP, and UI tests. |

---

## 6. Implementation tasks

Each task is a self-contained red/green vertical slice. Do not execute until authorized.

### Task 1: Schema migration, `harden.sql`, entity regeneration, Crockford CSPRNG codes & policies

**Files:**
- Create: `migration/src/mYYYYMMDD_HHMMSS_add_knowledge_hub_and_certificates.rs`, `src/models/event_certificates.rs`, `tests/migration/tc_mig_knowledge_certificates.rs`
- Modify: `migration/src/lib.rs`, `deploy/postgres/harden.sql`, `src/app.rs`, `src/models/{mod,events,speaker_submissions}.rs`, `src/models/_entities/*` (via `cargo loco db entities`), `src/authz/policies.rs`, `src/errors.rs`, `src/extractors/valid_json.rs`, `tests/migration/mod.rs`, `tests/queue/db_roles.rs`

- [ ] **Step 1: Generate migration, apply §2.1 SQL, run `cargo loco db migrate` & `cargo loco db entities`, and update `deploy/postgres/harden.sql` + `App::truncate`.**
- [ ] **Step 2: Write failing DB migration, privilege & unit tests:**
  - `tests/migration/tc_mig_knowledge_certificates.rs`: verifies `ck_events_recap_markdown_len` (`""` and `10_001` chars rejected), `ck_events_recording_url` & `ck_speaker_submissions_{recording_url,repo_url}` (`http://`, `javascript:`, whitespace, and `> 500` chars rejected; `https://` accepted), and `ck_event_certificates_*` (`I`/`L`/`O`/`U` in `certificate_code` rejected, `attendee` with non-null `topic_title_snapshot` rejected, `speaker` with `NULL` `topic_title_snapshot` rejected).
  - `tests/queue/db_roles.rs`: asserts `app_runtime` can `SELECT` and `INSERT` on `event_certificates`, while `UPDATE` and `DELETE` fail with `permission denied`.
  - Unit tests in `src/models/event_certificates.rs` & `src/authz/policies.rs`: verifies 80-bit `generate_random_certificate_code` format (`24` chars, Crockford alphabet), `normalize_certificate_code` (`fcaj-7k9m-2p4q-8r3t-5vwx`, `7K9M 2P4Q 8R3T 5VWX`, `i`/`l`→`1`, `o`→`0`, invalid `u` / wrong length rejected), and exhaustive policy truth tables.
- [ ] **Step 3: Implement `event_certificates` helpers, `AppError` variants, and policies; run `cargo test --test mod migration::tc_mig_knowledge_certificates`, `cargo test --test mod queue::db_roles`, and `cargo test --lib` until green.**

### Task 2: Post-Event Knowledge Hub endpoints (`API-123`, `API-124`) & `API-15/16/73` extensions

**Files:**
- Modify: `src/services/{events,speaker_submissions}.rs`, `src/controllers/{admin_events,speaker_submissions,admin_speaker_submissions}.rs`, `src/views/{events,speaker_submissions}.rs` (+ `src/services/speakers.rs` / `src/views/speakers.rs` if Wave 3 Plan 18 is present)
- Create: `tests/requests/knowledge_hub_and_certificates.rs` (registered in `tests/requests/mod.rs`)

- [ ] **Step 1: Write failing request tests in `tests/requests/knowledge_hub_and_certificates.rs`:**
  1. `API-123` (`PATCH /api/v1/admin/events/{event_id}/recap`): succeeds on `published` and `completed` events (`recap_markdown` + `recording_url`, plus clearing via `null` or `""`), does **not** bump `schedule_revision` or enqueue `event.schedule_changed`, rejects `draft` and `cancelled` events (`409 invalid_state_transition`), rejects non-`https://` URLs (`400 https_required`) and `> 10_000` char recaps (`400`), while `API-32` remains blocked on `completed` events.
  2. `API-124` (`PATCH /api/v1/me/speaker-submissions/{id}/resources`): `approved` speaker owner sets/clears `recording_url` & `repo_url` on `published` and `completed` events; non-owner (including an Admin!) receives `404` (`BL-06`); `pending`/`rejected`/`withdrawn` submissions receive `409 submission_not_approved`; `cancelled` events receive `409`.
  3. **Admin moderation & lock (`API-73`):** Admin edits/clears speaker `recording_url` & `repo_url` and sets `resources_locked_by_admin = true` on both `published` and `completed` events (while schedule time edits on `completed` events still fail with `409`); locked speaker receives `403 speaker_resources_locked` on `API-124` until unlocked by Admin.
  4. `API-15` (`EventView`), `API-14` (`EventSummaryView`), and `API-16` (`PublicProgramItemView`): expose `has_recap`, `has_recording`, `recap_markdown`, `recording_url`, and session `recording_url`/`repo_url` (with `null` on `cancelled` events).
- [ ] **Step 2: Implement `events::update_recap`, `speaker_submissions::update_owner_resources`, `API-73` moderation fields, and view extensions (including updating `owner_speaker_submission_view_exposes_participation_id_and_exact_keys` in `src/views/speaker_submissions.rs`).**
- [ ] **Step 3: Run `cargo test --test mod requests::knowledge_hub_and_certificates` and `cargo test --test mod requests::speaker_submissions` until green.**

### Task 3: Verifiable Certificates (`API-125`, `API-126`), `RegistrationView.checked_in_at` & Nginx throttling

**Files:**
- Create: `src/controllers/certificates.rs`, `src/views/certificates.rs`
- Modify: `src/app.rs`, `src/models/event_certificates.rs`, `src/services/{events,participation}.rs`, `src/controllers/registrations.rs`, `src/views/{mod,events,registrations}.rs`, `deploy/nginx/nginx.conf.template`, `deploy/monitoring/queries.sql`, `tests/requests/knowledge_hub_and_certificates.rs`

- [ ] **Step 1: Write failing certificate & privacy integration tests:**
  1. **No-show proof (`API-125`):** On a `completed` event, an `attendee/registered` user **without** an `event_check_ins` row receives **`403 attendance_not_verified`** (`0` rows inserted into `event_certificates`); an `attendee/registered` user **with** an `event_check_ins` row receives `201 Created` on first `POST` (`role_kind = "attendee"`, `topic_title = null`) and `200 OK` with the **exact same `certificate_code` and `issued_at`** on repeat or concurrent `POST`s (even if the user changes `users.name` afterward—proving snapshot immutability!).
  2. **Speaker certificate (`API-125`):** `speaker/approved` on a `completed` event (even without a door check-in) receives `201 Created` carrying `role_kind = "speaker"` and `topic_title == sub.topic_title`; `speaker/pending`, `rejected`, or `withdrawn` receives `409 certificate_ineligible`.
  3. **Lifecycle & `BL-06` guards (`API-125`):** `published` and `cancelled` events return `409 event_not_completed`; `draft` events and another user's `participation_id` (tested with both regular user and Admin callers) return `404 not_found`.
  4. **Public verification & zero PII (`API-126`):** `GET /api/v1/certificates/{code}` succeeds unauthenticated for canonical, lowercase, hyphenless, and Crockford-aliased (`o`→`0`, `i`/`l`→`1`) inputs; serialized JSON contains **zero** `email`, `user_id`, `participation_id`, `id`, or `ticket_code` keys; suspending the user causes `API-126` to return `404 not_found` (`Q45(b)`), and reactivating restores `200 OK`.
  5. **`RegistrationView` & `EventView.viewer`:** `API-18`/`API-19` (`participation::{list_mine_with_applications,get_mine_with_application}` + `MyApplicationRow`), `API-17`/`API-20` (`RegistrationView::new` callers in `src/controllers/registrations.rs`), and `API-65` populate `checked_in_at` accurately without N+1 queries, and `API-15` (`events::get_for_viewer`) populates `viewer.participation.{participation_id, checked_in}`.
- [ ] **Step 2: Implement `certificates` controller/views, `MyApplicationRow` + `RegistrationView.checked_in_at` batch query & `RegistrationView::new` updates, `ViewerParticipationView` fields in `events::get_for_viewer`, Nginx `location /api/v1/certificates/` `zone=auth` block, and a reconciliation query in `deploy/monitoring/queries.sql` asserting zero `attendee` certificates exist without a matching `event_check_ins` row or on non-`completed` events.**
- [ ] **Step 3: Run `cargo test --test mod requests::knowledge_hub_and_certificates`, `cargo test --test mod requests::registrations_read`, and `cargo test --test mod requests::registrations_write` until green.**

### Task 4: Frontend Knowledge Hub UI, Printable `@media print` Certificate & Public Verification Page

**Files:**
- Create: `frontend/src/lib/{safeUrl,certificatesApi}.ts`, `frontend/src/components/certificates/{CertificateDocument.tsx,certificates.css}`, `frontend/src/pages/me/MyCertificatePage.tsx`, `frontend/src/pages/public/CertificateVerifyPage.tsx`, `frontend/src/components/__tests__/KnowledgeHubAndCertificates.test.tsx` (+ shared `SafeMarkdown.tsx` if Wave 2 Plan 7 has not landed yet)
- Modify: `frontend/src/types/api.ts`, `frontend/src/App.tsx`, `frontend/src/components/events/{ProgramTab,EventCard}.tsx`, `frontend/src/pages/public/EventDetailPage.tsx`, `frontend/src/pages/me/{MyParticipationsPage,MySubmissionDetailPage}.tsx`, `frontend/src/pages/admin/{AdminEventDetailPage,AdminSubmissionDetailPage}.tsx`

- [ ] **Step 1: Write failing Vitest tests in `frontend/src/components/__tests__/KnowledgeHubAndCertificates.test.tsx`:**
  - `EventDetailPage` & `ProgramTab`: renders `SafeMarkdown` recap (escaping `<script>` / `javascript:` links), renders external `https://` event/session video & repo buttons (`rel="noopener noreferrer"`), and shows sidebar `"Xem / Tải chứng nhận"` only when eligible on `completed` events.
  - `MyParticipationsPage` & `MySubmissionDetailPage`: shows `"Chứng nhận tham dự"` only for checked-in `registered` rows on `completed` events (showing `"Chưa ghi nhận điểm danh"` for no-shows), shows `"Chứng nhận diễn giả"` for `approved` submissions on `completed` events, and submits/disables speaker `API-124` resource form when `resources_locked_by_admin` toggles.
  - `MyCertificatePage` & `CertificateVerifyPage`: calls `API-125` (`POST`), renders `CertificateDocument` + `QRCodeSVG` (`{origin}/certificates/{code}`) with **zero `[style]` attributes in the rendered DOM**, triggers `window.print()` on `"In / Lưu PDF"`, clears state on user switch, renders friendly `403 attendance_not_verified` notice, and verifies public `/certificates/:code` (`200` valid vs `404` invalid).
  - `AdminEventDetailPage` & `AdminSubmissionDetailPage`: submits `API-123` recap/recording updates with `Soạn thảo / Xem trước` tabs and `API-73` resource moderation on `completed` events.
- [ ] **Step 2: Implement TypeScript types, API clients, `certificates.css` (`@media print` A4 landscape), components, and page integrations.**
- [ ] **Step 3: Run full verification gates:**
  ```powershell
  cargo fmt --all -- --check
  cargo clippy --all-targets -- -D warnings
  cargo test
  npm.cmd --prefix frontend run lint
  npm.cmd --prefix frontend test
  npm.cmd --prefix frontend run build
  ```

---

## 7. Completion criteria & review questions for user

### Completion checklist (for future implementation)
- [ ] Admins can publish/edit/clear `recap_markdown` and `recording_url` on `published | completed` events (`API-123`) while core `API-32` schedule/capacity fields remain locked on `completed` events.
- [ ] Approved speakers can publish/clear session `recording_url` and `repo_url` (`API-124`), while Admins can edit, clear, or lock (`resources_locked_by_admin`) any session's links on `published | completed` events (`API-73`).
- [ ] Attendance certificates (`API-125`) are strictly gated to `completed` events **with verified `event_check_ins` rows** (`403 attendance_not_verified` for no-shows), speaker certificates carry `topic_title_snapshot`, and `event_certificates` is append-only (`REVOKE UPDATE, DELETE` in `harden.sql`).
- [ ] Public verification (`API-126` + `/certificates/:code`) uses 80-bit OS CSPRNG Crockford Base32 codes (`FCAJ-XXXX-XXXX-XXXX-XXXX`), is throttled at Nginx (`zone=auth`), hides suspended accounts (`Q45(b)`), and exposes zero `user_id`, `email`, or `participation_id` PII.
- [ ] Printable certificates (`/me/participations/:participationId/certificate`) use external `@media print` A4 landscape rules and `QRCodeSVG` with zero inline `style={{}}` violations under `config/production.yaml` CSP.

### Design choices to confirm during your review
1. **Speaker resource moderation (`API-124` + `API-73`):** Do you confirm allowing `approved` speakers' `https://`-validated `recording_url` and `repo_url` links to appear immediately on `published | completed` events while giving Admins edit/clear + `resources_locked_by_admin` override via `API-73` (or would you prefer strict pre-publication Admin approval like `ADR-022` binary slide files)?
2. **Speaker certificate check-in rule (`API-125`):** Keep `speaker/approved` eligible on `completed` events without requiring a door `event_check_ins` scan (so remote/online guest speakers still receive Speaker Certificates), while strictly requiring `event_check_ins` for all `attendee/registered` Attendance Certificates?
3. **Immutable name snapshot:** Confirm freezing `recipient_name_snapshot`, `event_title_snapshot`, and `topic_title_snapshot` at first certificate issuance (`REVOKE UPDATE, DELETE` credential immutability)?
