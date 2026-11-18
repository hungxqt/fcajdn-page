# Community Topic Bank and Open Call-for-Speakers Demand Voting Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names (and execute `modern-web-guidance` first before writing frontend HTML/CSS/TSX) when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `docs/superpowers/2026-11-17-feature-recommendations.md`, `install.ps1`, or any other plan during planning.

**Goal:** Give the community an evergreen, year-round **Topic Bank & Demand Voting** board (`/topics`) where verified members propose and upvote desired session topics between events, speakers claim open topics directly into event CFP proposals (`API-21`), and organizers see live audience demand prioritized automatically through the full `open → scheduled → fulfilled` lifecycle.

**Architecture:**
1. **`REVOKE DELETE` & `API-33`-safe Topic Bank Schema (`community_topic_requests`, `community_topic_votes`, `speaker_submissions.source_topic_request_pid`):** Add `community_topic_requests` (`author_user_id ON DELETE RESTRICT`, `title VARCHAR(160)`, `description`, `tags TEXT[] CHECK (cardinality(tags) <= 8)`, `desired_format IN ('talk', 'workshop', 'panel', 'lightning')`, `status IN ('open', 'scheduled', 'fulfilled', 'archived', 'hidden', 'withdrawn')`, `vote_count INTEGER NOT NULL DEFAULT 0 CHECK (vote_count >= 0)`, `linked_event_id BIGINT NULL REFERENCES events(id) ON DELETE SET NULL`, `linked_submission_id BIGINT NULL REFERENCES speaker_submissions(id) ON DELETE SET NULL`) and `community_topic_votes` (`UNIQUE (topic_id, user_id)`, `active BOOLEAN`). Enforce `REVOKE DELETE ON community_topic_requests, community_topic_votes FROM app_runtime;` in `deploy/postgres/harden.sql`, pre-delete reset in `events::delete` (`API-33`), and strict DAG child-first truncation in `App::truncate`. Store `source_topic_request_pid UUID NULL` on `speaker_submissions` (preserving a cycle-free FK DAG for `App::truncate`).
2. **Vietnamese Diacritic-Insensitive Trigram Search (`f_vn_fold` + `pg_trgm`) & Race-Free Voting / Drift Reconciliation:** Reuse Wave 2 Finding 6's superuser-free `public.f_vn_fold(text)` (`pg_trgm` `GIN` expression index on `f_vn_fold(title)` + `GIN (tags)`) and Rust `fold_vn_search` / `parse_vn_search_patterns` in `src/extractors/listing.rs`. Gate topic creation (`API-162`, `<= 5` `open` topics per rolling 30d under `users FOR UPDATE`) and upvoting (`API-163`, `1` active vote/user/topic under `community_topic_requests FOR UPDATE`) to `active` users with `email_verified_at IS NOT NULL` (`403 email_not_verified` otherwise), and reconcile `vote_count` via `topic_vote_counter_drift` in `ops::collect_snapshot`.
3. **Closed-Loop Topic → CFP Proposal → Completed Event Lifecycle (`API-161..165` + `API-21`):** On `/topics` (`TopicBankPage.tsx`), speakers click `"Nhận trình bày chủ đề này"` to pick an open-CFP published event and pre-fill `ApplyToSpeakPage.tsx` (`?topic_request_id=<pid>`, passing optional `source_topic_request_id` on `API-21`). Approving the linked proposal (`API-40`) atomically transitions `open → scheduled` (`linked_event_id`, `linked_submission_id`); withdrawing (`API-25`), revoking (Wave 2 `API-93`), or cancelling the linked event (`API-34`) reverts `scheduled → open`; and `events::Model::complete_past` (`src/models/events.rs`) automatically transitions `scheduled → fulfilled` inside its existing transaction when the event completes.

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17 (`pg_trgm` trusted extension + `public.f_vn_fold`), React 19, TypeScript, Vite, Vitest, and Testing Library. Zero new Rust crates, zero new npm packages, zero new background workers.

**Spec:** Wave 5 Finding 37 (board `#107`) and sections 1–6 below. Assigned API IDs: **`API-161..165`**, plus optional `source_topic_request_id` on `API-21` (`POST /api/v1/events/{event_id}/speaker-submissions`). Baseline references: [`src/services/speaker_submissions.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/speaker_submissions.rs), [`src/controllers/speaker_submissions.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/controllers/speaker_submissions.rs), [`src/views/speaker_submissions.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/views/speaker_submissions.rs), [`src/models/events.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/events.rs), [`src/services/events.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/events.rs), [`src/services/ops.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/ops.rs), [`src/extractors/listing.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/extractors/listing.rs), [`src/app.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs), [`deploy/postgres/harden.sql`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql), [`config/production.yaml`](file:///C:/cmd-folder/fcaj-sharing/web-source/config/production.yaml), [`frontend/src/App.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/App.tsx), [`frontend/src/pages/me/ApplyToSpeakPage.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/pages/me/ApplyToSpeakPage.tsx), [`frontend/src/lib/search.ts`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/lib/search.ts), `AGENTS.md`, and `.claude/skills/loco/{SKILL,doctrine}.md`. All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **“Generate, then edit.”** Generate scaffolding via:
  - `cargo loco generate migration add_community_topic_bank`
  - `cargo loco generate controller community_topics --api`
  Register the migration at `// inject-above` in [`migration/src/lib.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/lib.rs), wire routes in [`src/app.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs), run `cargo loco db migrate` and `cargo loco db entities`, and never hand-edit `src/models/_entities/` or already-applied migrations.
- **“Use the batteries.”** Add zero Rust crates and zero npm packages. Reuse `CurrentUser`, `OptionalUser`, `RequireAdmin`, `ValidJson`, `OptionalValidJson`, `ValidQuery`, `PageParams`, `begin_locking_tx` (`SET LOCAL lock_timeout = '3s'`), `fetch_page`, `AppSettings`, `Card`, `Badge`, `Alert`, `Modal`, `Pagination`, `foldVietnameseSearch`, and `hasMinSearchTermLength`.
- **“Fat model, slim controller.”** Place `TopicFormat` / `TopicStatus` parsing, `before_save` invariants, `find_by_pid_for_update` / `find_by_pid_for_share`, `fulfill_scheduled_for_events_in_tx`, `reopen_scheduled_for_submission_in_tx`, `reopen_scheduled_for_event_in_tx`, and vote-drift reconciliation queries on `src/models/community_topic_requests.rs` and `src/models/community_topic_votes.rs`; keep multi-aggregate locking, quota enforcement, and search/list orchestration in `src/services/community_topics.rs`; keep HTTP controllers thin.
- **Hard security, concurrency & domain invariants (CRITICAL):**
  1. **Zero overlap with existing `API-01..130` and peer Wave 5 allocations:** Uses **`API-161..165`** (+ optional `source_topic_request_id` on `API-21`) exclusively; does not touch `API-166` (Finding 38).
  2. **`REVOKE DELETE` & `API-33` draft-delete safety:** [`deploy/postgres/harden.sql`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql) enforces `REVOKE DELETE ON community_topic_requests, community_topic_votes FROM app_runtime;`. `linked_event_id BIGINT NULL REFERENCES events(id) ON DELETE SET NULL` and `linked_submission_id BIGINT NULL REFERENCES speaker_submissions(id) ON DELETE SET NULL` ensure `DELETE FROM events` in `events::delete` (`API-33`) never fails or requires `DELETE` privileges on topic rows; additionally, `API-165` forbids linking `draft` events and `events::delete` defensively clears `linked_event_id` before deleting the draft event.
  3. **Strict FK DAG for `App::truncate`:** Store `source_topic_request_pid UUID NULL` (indexed, validated on `API-21`) on `speaker_submissions` rather than a bidirectional `BIGINT` FK back to `community_topic_requests`, keeping `community_topic_votes → community_topic_requests → speaker_submissions → event_participations → events → users` a 100% cycle-free DAG so single-table `truncate_table` in `App::truncate` works cleanly without `CASCADE`.
  4. **Verified-account gating (`API-162` & `API-163`):** Creating topics (`API-162`) and voting (`API-163`) require `CurrentUser` with `actor.status == AccountStatus::Active` **and** `user.email_verified_at.is_some()` (`403 email_not_verified` via `AppError::EmailNotVerified` otherwise).
  5. **Race-free `<= 5` open/30d quota & `vote_count` counter parity:**
     - `API-162` locks `users FOR UPDATE` on `actor.id` before checking `COUNT(*) WHERE author_user_id = $1 AND status = 'open' AND created_at >= now() - interval '30 days'` (`409 topic_request_limit_reached`), preventing parallel POST bypasses.
     - `API-163` locks `community_topic_requests FOR UPDATE`, upserts `community_topic_votes (topic_id, user_id)` with `active BOOLEAN`, and increments/decrements `vote_count` strictly when `active` flips—maintaining `topic_vote_counter_drift = 0` in `ops::collect_snapshot`.
  6. **Public privacy & `BL-06` anti-probing:** Public `API-161` responses emit zero email addresses (only `{ id, name }` for active authors, `null` if suspended/deactivated), exclude `status = 'hidden'` for all non-Admin callers (`403 forbidden` if explicitly requested), exclude `status = 'withdrawn'` unless `mine = true` (authenticated owner) or `Role::Admin`, expose `admin_note` strictly to `is_mine || is_admin`, and treat `'hidden'` (non-Admin) and non-owned `'withdrawn'` rows identically on `API-163`/`API-164` (`404 not_found`).
  7. **Deadlock-free canonical global lock order (`events → event_participations → speaker_submissions → speaker_submission_fallbacks → community_topic_requests → users`):** Every cross-aggregate path (`API-21`, `API-25`, `API-33`, `API-34`, `API-40`, `API-165`, `complete_past`) traverses this exact left-to-right order.
  8. **Strict CSP compliance (`style-src 'self'`):** [`config/production.yaml`](file:///C:/cmd-folder/fcaj-sharing/web-source/config/production.yaml) enforces `style-src 'self'` and `X-Frame-Options: "DENY"`. Zero inline `style={{ ... }}` attributes in any new or modified `.tsx` file (and clean up the two existing inline `style={{ ... }}` attributes in [`frontend/src/pages/me/ApplyToSpeakPage.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/pages/me/ApplyToSpeakPage.tsx) lines 96 and 101 when modifying it).
- Future verification commands before completion: `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-18. Recheck before implementation.

| Existing file | Verified current behavior |
|---|---|
| [`src/services/speaker_submissions.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/speaker_submissions.rs#L429-L455) & [`L1005-L1013`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/speaker_submissions.rs#L1005-L1013) | `submit_proposal` (`API-21`) requires an already-`published` `event_id` with `speaker_applications_enabled = true` and `now < speaker_application_closes_at.unwrap_or(starts_at)`; `admin_approve` (`API-40`) locks `events FOR UPDATE` → `event_participations FOR UPDATE` → `speaker_submissions FOR UPDATE` → `speaker_submission_fallbacks FOR UPDATE` → `users FOR SHARE` (`id ASC`), enforces `max_speakers`, and calls `bump_speaker_counter`. |
| [`src/controllers/speaker_submissions.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/controllers/speaker_submissions.rs#L37-L68) & [`src/views/speaker_submissions.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/views/speaker_submissions.rs#L253-L280) | `CreateSubmissionParams` omits `deny_unknown_fields` and has no `source_topic_request_id`; `SpeakerSubmissionView` exposes no `source_topic_request_id`. |
| [`src/models/events.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/events.rs#L564-L609) & [`src/services/events.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/events.rs#L827-L837) | `events::Model::complete_past` locks `published` events with `ends_at <= now()` `ORDER BY id ASC FOR UPDATE SKIP LOCKED` and transitions them to `'completed'`; `events::delete` (`API-33`) executes `Entity::delete_by_id(g.event.id).exec(&tx)` on `draft` events; `events::cancel` (`API-34`, lines 951–980) cancels `published` events. |
| [`migration/src/m20261220_000001_events.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/m20261220_000001_events.rs#L15-L58) & [`migration/src/m20261301_000001_event_participations.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/m20261301_000001_event_participations.rs#L71-L93) | Defines `events` (`status IN ('draft','published','cancelled','completed')`) and `speaker_submissions` (`id BIGINT IDENTITY`, `pid UUID`, `participation_id UNIQUE`). |
| [`src/services/ops.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/ops.rs#L20-L136) & [`L241-L315`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/ops.rs#L241-L315) | `OpsSnapshot` and `collect_snapshot` compute counter-drift checks (`registration_counter_drift`, `approved_speaker_count_drift`, `v110_capacity_invariant_drift`) and emit named breaches. |
| [`src/extractors/listing.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/extractors/listing.rs#L58-L110) & [`frontend/src/lib/search.ts`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/lib/search.ts#L1-L29) | Frontend already exports `foldVietnameseSearch` and `hasMinSearchTermLength`; backend `listing.rs` currently provides `PageParams` and `ilike_pattern`, while Wave 2 Finding 6 defines `fold_vn_search` / `parse_vn_search_patterns` and `public.f_vn_fold(text)`. |
| [`deploy/postgres/harden.sql`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql#L1-L51) & [`src/app.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs#L165-L200) | Revokes `DELETE` on domain/audit tables for `app_runtime`; `App::truncate` truncates tables strictly child-before-parent (`speaker_session_feedbacks` → ... → `speaker_submissions` → ... → `events` → ... → `users`). |
| [`config/production.yaml`](file:///C:/cmd-folder/fcaj-sharing/web-source/config/production.yaml#L53-L56) | Enforces `Content-Security-Policy` with `style-src 'self'`, `script-src 'self'`, `object-src 'none'`, `frame-ancestors 'none'`, and `X-Frame-Options: "DENY"`. |
| [`frontend/src/App.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/App.tsx#L39-L42) & [`L90-L95`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/App.tsx#L90-L95) & [`frontend/src/pages/me/ApplyToSpeakPage.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/pages/me/ApplyToSpeakPage.tsx#L12-L174) | Public routes cover only `/events` and `/events/:eventId`; `ApplyToSpeakPage` mounts only at `/events/:eventId/apply` with no `topic_request_id` query prefill (and contains two legacy inline `style={{...}}` attributes at lines 96 & 101). |

### Topic Lifecycle & Role Capability Matrix

| Action / Surface | Guest | Unverified `User` | Verified `User` (`author` / member) | Global `Admin` |
|---|---|---|---|---|
| `API-161` `GET /api/v1/topics` (public `open`, `scheduled`, `fulfilled`, `archived`) | **Allow** (`viewer_has_voted: false`) | **Allow** | **Allow** (`viewer_has_voted`, `is_mine`) | **Allow** (also sees `hidden`, `withdrawn` via `status`) |
| `API-161` `GET /api/v1/topics?mine=true` | `401 unauthorized` | **Allow** (`200`, empty or own) | **Allow** (own `open`, `scheduled`, `fulfilled`, `archived`, `withdrawn`) | **Allow** |
| `API-162` `POST /api/v1/topics` | `401 unauthorized` | `403 email_not_verified` | **Allow** (`<= 5` `open` / 30d) | **Allow** (`<= 5` `open` / 30d) |
| `API-163` `PUT /api/v1/topics/{id}/vote` (`open` topics only) | `401 unauthorized` | `403 email_not_verified` | **Allow** (`1` active vote/user/topic) | **Allow** (`1` active vote/user/topic) |
| `API-164` `POST /api/v1/me/topics/{id}/withdraw` (`open` only, author only) | `401 unauthorized` | `403 forbidden` / `404` if not owner | **Allow** on own `open` topic (`404` if not owner) | **Allow** on own `open` topic (`404` if not owner) |
| `API-165` `PATCH /api/v1/admin/topics/{id}` | `401 unauthorized` | `403 forbidden` | `403 forbidden` | **Allow** (`open`, `scheduled`, `fulfilled`, `archived`, `hidden`, links, `admin_note`) |
| `API-21` `POST /api/v1/events/{event_id}/speaker-submissions` (`source_topic_request_id`) | `401 unauthorized` | **Allow** (existing `API-21` rule on `open` topic) | **Allow** (links `source_topic_request_pid`; `open → scheduled` on `API-40`) | **Allow** (another Admin approves on `API-40`) |

### Proposed product defaults (for user review)

1. **API numbering (`API-161..165` + `API-21` extension):** Strictly contiguous after Wave 5 `API-156..160` (Finding 36), leaving `API-166` reserved for Finding 38 with zero overlap.
2. **Initial `vote_count = 0` on topic creation (`API-162`):** New topics start with `vote_count = 0` and zero rows in `community_topic_votes` (maintaining strict `vote_count == COUNT(active = true)` parity), allowing the author and any verified member to upvote via `API-163`.
3. **Rolling 30-day open-request cap (`max_open_requests_per_30d = 5`, `window_days = 30`):** Configurable in `settings.topics`. Withdrawn, archived, hidden, scheduled, and fulfilled topics do not count against the `5` active `open` slots, rewarding successful or withdrawn proposals cleanly.
4. **Multiple speaker proposals may reference the same `open` topic; first approved (`API-40`) claims `scheduled`:** While proposals are `pending`, the topic stays `open` so a rejected submission never blocks another speaker. Once one linked submission is approved (`API-40`), the topic transitions `open → scheduled`; if that speaker withdraws (`API-25`), is revoked (Wave 2 `API-93`), or the event is cancelled (`API-34`), it automatically reopens `scheduled → open`.

---

## 2. Database, lock-ordering, and authorization contracts

### 2.1. Schema migration (`add_community_topic_bank`)

Forward-only raw SQL migration (no manual `BEGIN`/`COMMIT`; `NOSUPERUSER` `app_owner` compatible; idempotent `pg_trgm` and `public.f_vn_fold(text)` setup so Wave 5 executes safely whether or not Wave 2 Finding 6 has already run):

```sql
SET LOCAL lock_timeout = '5s';

-- Trusted in PostgreSQL 17 (`trusted = true`): runnable by NOSUPERUSER `app_owner`.
CREATE EXTENSION IF NOT EXISTS pg_trgm WITH SCHEMA public;

CREATE OR REPLACE FUNCTION public.f_vn_fold(input text)
RETURNS text
LANGUAGE sql
IMMUTABLE PARALLEL SAFE STRICT
AS $$
  SELECT regexp_replace(
    translate(
      normalize(lower(input), NFD),
      'đłø',
      'dlo'
    ),
    '[\u0300-\u036f]+',
    '',
    'g'
  );
$$;

GRANT EXECUTE ON FUNCTION public.f_vn_fold(text) TO app_runtime;

CREATE TABLE community_topic_requests (
  id                   BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid                  UUID NOT NULL,
  author_user_id       BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  title                VARCHAR(160) NOT NULL,
  description          TEXT NULL,
  tags                 TEXT[] NOT NULL DEFAULT '{}',
  desired_format       VARCHAR(16) NOT NULL,
  status               VARCHAR(16) NOT NULL DEFAULT 'open',
  vote_count           INTEGER NOT NULL DEFAULT 0,
  linked_event_id      BIGINT NULL REFERENCES events(id) ON DELETE SET NULL,
  linked_submission_id BIGINT NULL REFERENCES speaker_submissions(id) ON DELETE SET NULL,
  admin_note           TEXT NULL,
  moderated_by         BIGINT NULL REFERENCES users(id) ON DELETE RESTRICT,
  moderated_at         TIMESTAMPTZ NULL,
  scheduled_at         TIMESTAMPTZ NULL,
  fulfilled_at         TIMESTAMPTZ NULL,
  withdrawn_at         TIMESTAMPTZ NULL,
  created_at           TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at           TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_community_topic_requests_pid UNIQUE (pid),
  CONSTRAINT ck_community_topic_requests_title_len CHECK (
    char_length(btrim(title)) BETWEEN 5 AND 160
  ),
  CONSTRAINT ck_community_topic_requests_desc_len CHECK (
    description IS NULL OR char_length(description) <= 3000
  ),
  CONSTRAINT ck_community_topic_requests_tags_len CHECK (
    cardinality(tags) <= 8
  ),
  CONSTRAINT ck_community_topic_requests_format CHECK (
    desired_format IN ('talk', 'workshop', 'panel', 'lightning')
  ),
  CONSTRAINT ck_community_topic_requests_status CHECK (
    status IN ('open', 'scheduled', 'fulfilled', 'archived', 'hidden', 'withdrawn')
  ),
  CONSTRAINT ck_community_topic_requests_vote_count CHECK (
    vote_count >= 0
  ),
  CONSTRAINT ck_community_topic_requests_admin_note_len CHECK (
    admin_note IS NULL OR char_length(admin_note) <= 1000
  ),
  CONSTRAINT ck_community_topic_requests_withdrawn CHECK (
    (status = 'withdrawn') = (withdrawn_at IS NOT NULL)
  ),
  CONSTRAINT ck_community_topic_requests_link_state CHECK (
    (status IN ('scheduled', 'fulfilled'))
    OR (linked_event_id IS NULL AND linked_submission_id IS NULL)
  )
);

-- Public/Admin topic bank list sorting & status filtering
CREATE INDEX ix_community_topic_requests_status_votes
  ON community_topic_requests (status, vote_count DESC, created_at DESC, id DESC);

CREATE INDEX ix_community_topic_requests_author_created
  ON community_topic_requests (author_user_id, created_at DESC, id DESC);

CREATE INDEX ix_community_topic_requests_linked_event
  ON community_topic_requests (linked_event_id)
  WHERE linked_event_id IS NOT NULL;

CREATE INDEX ix_community_topic_requests_linked_submission
  ON community_topic_requests (linked_submission_id)
  WHERE linked_submission_id IS NOT NULL;

CREATE INDEX ix_community_topic_requests_moderated_by
  ON community_topic_requests (moderated_by)
  WHERE moderated_by IS NOT NULL;

-- Vietnamese diacritic-insensitive trigram search + tag containment
CREATE INDEX ix_community_topic_requests_title_vn_trgm
  ON community_topic_requests USING gin (public.f_vn_fold(title) public.gin_trgm_ops);

CREATE INDEX ix_community_topic_requests_tags_gin
  ON community_topic_requests USING gin (tags);

CREATE TABLE community_topic_votes (
  id         BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  topic_id   BIGINT NOT NULL REFERENCES community_topic_requests(id) ON DELETE RESTRICT,
  user_id    BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  active     BOOLEAN NOT NULL DEFAULT true,
  created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_community_topic_votes_topic_user UNIQUE (topic_id, user_id)
);

CREATE INDEX ix_community_topic_votes_topic_active
  ON community_topic_votes (topic_id)
  WHERE active = true;

CREATE INDEX ix_community_topic_votes_user_active
  ON community_topic_votes (user_id, topic_id)
  WHERE active = true;

-- Provenance UUID on speaker_submissions (strict DAG: zero mutual FK cycle with community_topic_requests)
ALTER TABLE speaker_submissions
  ADD COLUMN source_topic_request_pid UUID NULL;

CREATE INDEX ix_speaker_submissions_source_topic_pid
  ON speaker_submissions (source_topic_request_pid)
  WHERE source_topic_request_pid IS NOT NULL;
```

Dev-only `down` migration:
```sql
SET LOCAL lock_timeout = '5s';

DROP INDEX IF EXISTS ix_speaker_submissions_source_topic_pid;
ALTER TABLE speaker_submissions DROP COLUMN IF EXISTS source_topic_request_pid;

DROP TABLE IF EXISTS community_topic_votes;
DROP TABLE IF EXISTS community_topic_requests;
```
*(Leave `pg_trgm` and `public.f_vn_fold` installed on `down` because Wave 2 Finding 6 indexes may reference them.)*

Required companion updates:
1. **[`deploy/postgres/harden.sql`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql):**
   ```sql
   -- Wave 5 (Finding 37): community topic requests and votes transition status/active flags in place, never physically deleted.
   REVOKE DELETE ON community_topic_requests, community_topic_votes FROM app_runtime;
   GRANT EXECUTE ON FUNCTION public.f_vn_fold(text) TO app_runtime;
   ```
2. **[`src/services/events.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/events.rs#L827-L837) (`delete`, `API-33`):**
   Even though `API-21` and `API-165` forbid linking `draft` events, lock and reset any `community_topic_requests` referencing `g.event.id` (`ORDER BY id ASC FOR UPDATE`) right before `Entity::delete_by_id(g.event.id)`:
   ```sql
   UPDATE community_topic_requests
      SET status = CASE WHEN status IN ('scheduled', 'fulfilled') THEN 'open' ELSE status END,
          linked_event_id = NULL,
          linked_submission_id = NULL,
          scheduled_at = NULL,
          fulfilled_at = NULL,
          updated_at = now()
    WHERE linked_event_id = $1::bigint
   ```
   Combined with `ON DELETE SET NULL`, `DELETE FROM events` always succeeds cleanly with zero `DELETE` privilege required on `community_topic_requests`.
3. **[`src/app.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs#L176-L198) (`App::truncate`):**
   Truncate `community_topic_votes::Entity` first, then `community_topic_requests::Entity` **before** `speaker_submissions::Entity`, `events::Entity`, and `users::Entity`.

### 2.2. Canonical global lock order & deadlock-freedom proof

```mermaid
flowchart LR
    E["1. events FOR UPDATE"] --> P["2. event_participations FOR UPDATE (id ASC)"]
    P --> S["3. speaker_submissions FOR UPDATE"]
    S --> F["4. speaker_submission_fallbacks FOR UPDATE"]
    F --> T["5. community_topic_requests (FOR SHARE on API-21; FOR UPDATE id ASC on API-40/25/34/163..165/complete_past)"]
    T --> U["6. users (FOR SHARE id ASC; FOR UPDATE on API-162 author)"]
    U --> V["7. community_topic_votes / leaf inserts"]
```

Every write path follows this exact DAG left-to-right with zero backward edges:
1. **`API-162` (`create_topic`)**: `users FOR UPDATE` (`actor.id`) -> check `Active` + `email_verified_at.is_some()` + count `open` topics in last `window_days` -> insert `community_topic_requests`.
2. **`API-163` (`vote_topic`)**: `community_topic_requests FOR UPDATE` -> `users FOR SHARE` (`actor.id`) -> upsert `community_topic_votes` -> update `community_topic_requests.vote_count`.
3. **`API-164` (`withdraw_topic`)**: `community_topic_requests FOR UPDATE` -> `users FOR SHARE` (`actor.id`) -> verify owner & `status == 'open'` -> set `status = 'withdrawn'`.
4. **`API-165` (`admin_moderate_topic`)**: Pre-read target `linked_event_pid` / `linked_submission_pid` -> lock `events FOR UPDATE` (if linking) -> `event_participations FOR UPDATE` -> `speaker_submissions FOR UPDATE` (if linking submission) -> `community_topic_requests FOR UPDATE` -> `users FOR SHARE` (`sorted_unique_ids`).
5. **`API-21` (`submit_proposal` with `source_topic_request_id`)**: `events FOR UPDATE` -> `event_participations FOR UPDATE` -> `community_topic_requests FOR SHARE` (verify exists, non-`hidden`, `status == 'open'`) -> insert `event_participations`, `speaker_submissions (source_topic_request_pid)` -> `outbox_events`.
6. **`API-40` (`admin_approve`)**: `events FOR UPDATE` -> `event_participations FOR UPDATE` -> `speaker_submissions FOR UPDATE` -> `speaker_submission_fallbacks FOR UPDATE` -> (if `source_topic_request_pid.is_some()`) `community_topic_requests FOR UPDATE` -> `users FOR SHARE` (`id ASC`) -> approve submission & transition `open → scheduled` (`linked_event_id`, `linked_submission_id`).
7. **`API-25` (`withdraw_proposal`), Wave 2 `API-93` (`admin_revoke`), `API-34` (`events::cancel`), & `complete_past`**: Lock `events FOR UPDATE` -> (`event_participations` / `speaker_submissions FOR UPDATE` when applicable) -> `community_topic_requests FOR UPDATE (ORDER BY id ASC)` -> reopen `scheduled → open` (`API-25`, `API-93`, `API-34`) or fulfill `scheduled → fulfilled` (`complete_past`).

### 2.3. Pure policy helpers, search normalization parity & counter-drift reconciliation

1. **Pure policy helpers (`src/authz/policies.rs`, unit-tested):**
   - `can_create_or_vote_topic(actor: &Actor, email_verified: bool) -> bool`: `actor.status == AccountStatus::Active && email_verified`.
   - `can_withdraw_topic(actor: &Actor, author_user_id: i64, topic_status: &str) -> bool`: `actor.status == AccountStatus::Active && actor.id == author_user_id && topic_status == "open"`.
   - `can_moderate_topics(actor: &Actor) -> bool`: `actor.role == Role::Admin && actor.status == AccountStatus::Active`.
2. **Rust ↔ SQL Vietnamese folding (`src/extractors/listing.rs`):**
   Reuse `fold_vn_search(input: &str) -> String` and `parse_vn_search_patterns(raw_q: &str) -> Result<(String, String), AppError>` (defining them in `src/extractors/listing.rs` matching `public.f_vn_fold` and [`frontend/src/lib/search.ts`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/lib/search.ts) if Wave 2 Finding 6 is not yet merged, or calling them directly if already present). Query matches `public.f_vn_fold(title) LIKE $folded ESCAPE chr(92)` OR `EXISTS (SELECT 1 FROM unnest(tags) AS t WHERE public.f_vn_fold(t) LIKE $folded ESCAPE chr(92))`.
3. **Ops drift invariant (`src/services/ops.rs`):**
   Add `pub topic_vote_counter_drift: i64` to `OpsSnapshot` and push `"topic_vote_counter_drift_gt_0"` in `breaches()`:
   ```sql
   (SELECT COUNT(*) FROM (
      SELECT t.id
      FROM community_topic_requests t
      LEFT JOIN community_topic_votes v ON v.topic_id = t.id
      GROUP BY t.id
      HAVING t.vote_count <> COUNT(v.id) FILTER (WHERE v.active = true)
    ) AS topic_vote_drift) AS topic_vote_counter_drift
   ```

---

## 3. HTTP API contracts (`API-161..165` + `API-21` extension + error codes)

### 3.1. `API-161` — `GET /api/v1/topics`

- **Auth:** `OptionalUser` (`Cache-Control: no-store` + `Vary: Authorization`, matching `/api/` responses behind [`deploy/nginx/nginx.conf.template`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/nginx/nginx.conf.template#L120-L125)).
- **Query (`ValidQuery<ListTopicsQuery>`):**
  - `id: Option<Uuid>` (optional single-topic lookup by `pid`, used by `ApplyToSpeakPage.tsx` prefill)
  - `q: Option<String>` (`2..=100` folded base chars via `parse_vn_search_patterns`)
  - `tag: Option<String>` (trimmed lowercase match against `tags`, `2..=50` chars)
  - `format: Option<String>` (`all` | `talk` | `workshop` | `panel` | `lightning`)
  - `status: Option<String>` (`all` default -> `('open', 'scheduled', 'fulfilled')` for non-Admin; `open` | `scheduled` | `fulfilled` | `archived` | `hidden` [Admin only, `403` otherwise] | `withdrawn` [Admin or `mine=true` only, `403` otherwise] | `all_admin` [Admin only -> all 6 statuses])
  - `mine: Option<bool>` (`401 unauthorized` if `true` and unauthenticated; shows caller's topics across `('open', 'scheduled', 'fulfilled', 'archived', 'withdrawn')`)
  - `sort: Option<String>` (`-votes` default [`vote_count DESC, created_at DESC, id DESC`] | `-created_at` | `votes` | `created_at`)
  - `page: PageParams` (`default page_size = 20`, `max = 100`)
- **Response `200 OK` (`ListResponse<TopicRequestView>`):**
  ```json
  {
    "data": [
      {
        "id": "9c1e0000-0000-4000-8000-000000000301",
        "title": "Xây dựng REST API chịu tải cao với Rust & SeaORM",
        "description": "Mong muốn có buổi chia sẻ thực chiến về connection pool, lock_timeout và migration an toàn.",
        "tags": ["rust", "seaorm", "postgres"],
        "desired_format": "workshop",
        "status": "open",
        "vote_count": 24,
        "viewer_has_voted": true,
        "is_mine": false,
        "author": { "id": "8a100000-0000-4000-8000-000000000012", "name": "Trần Minh Khoa" },
        "linked_event": null,
        "linked_submission_id": null,
        "admin_note": null,
        "scheduled_at": null,
        "fulfilled_at": null,
        "withdrawn_at": null,
        "created_at": "2026-11-18T02:00:00Z",
        "updated_at": "2026-11-18T03:00:00Z"
      }
    ],
    "meta": { "page": 1, "page_size": 20, "total_pages": 1, "total_items": 1 }
  }
  ```

### 3.2. `API-162` — `POST /api/v1/topics`

- **Auth:** `CurrentUser` (`Active` + `email_verified_at.is_some()`, `403 email_not_verified` otherwise; `Cache-Control: no-store`).
- **Request body (`ValidJson<CreateTopicParams>`, `#[serde(deny_unknown_fields)]`):**
  - `title: String` (`single_line`, `5..=160` chars)
  - `description: Option<String>` (`multi_line_opt`, `<= 3000` chars)
  - `tags: Vec<String>` (deduplicated lowercase/trimmed, max `8` tags, each `2..=50` chars, rejecting comma/control/blank tags)
  - `desired_format: String` (`"talk" | "workshop" | "panel" | "lightning"`)
- **Responses:**
  - `201 Created` (`TopicRequestView`, `Location: /api/v1/topics?id=<pid>`, `vote_count: 0`)
  - `409 topic_request_limit_reached` (`errors: { "limit": 5, "window_days": 30 }`) when the user already has `>= 5` `open` requests created in the past `30` days.

### 3.3. `API-163` — `PUT /api/v1/topics/{topic_id}/vote`

- **Auth:** `CurrentUser` (`Active` + `email_verified_at.is_some()`, `403 email_not_verified` otherwise; `Cache-Control: no-store`).
- **Request body (`OptionalValidJson<VoteTopicParams>`, `#[serde(deny_unknown_fields)]`):**
  - `voted: Option<bool>` — `Some(true)` sets vote active idempotently; `Some(false)` sets vote inactive idempotently; omitted/`null` toggles current state.
- **Responses:**
  - `200 OK` (`TopicRequestView` with updated `vote_count` and `viewer_has_voted`)
  - `404 not_found` (missing `topic_id`, or `status == 'hidden'` for non-Admin)
  - `409 topic_not_votable` (`errors: { "status": topic.status }`) when `status != 'open'`.

### 3.4. `API-164` — `POST /api/v1/me/topics/{topic_id}/withdraw`

- **Auth:** `CurrentUser` (`Cache-Control: no-store`).
- **Behavior & Responses:**
  - `404 not_found` if `topic_id` does not exist or `topic.author_user_id != actor.id` (`BL-06`).
  - Idempotent `200 OK` (`TopicRequestView`) if already `withdrawn`.
  - Transitions `open → withdrawn` (`withdrawn_at = now()`) -> `200 OK`.
  - `409 topic_not_withdrawable` (`errors: { "status": topic.status }`) if `status IN ('scheduled', 'fulfilled', 'archived', 'hidden')`.

### 3.5. `API-165` — `PATCH /api/v1/admin/topics/{topic_id}`

- **Auth:** `RequireAdmin` (`Cache-Control: no-store`).
- **Request body (`ValidJson<AdminUpdateTopicParams>`, `#[serde(deny_unknown_fields)]`):**
  - `status: Option<String>` (`'open' | 'scheduled' | 'fulfilled' | 'archived' | 'hidden'`)
  - `admin_note: Option<Option<String>>` (`<= 1000` chars)
  - `linked_event_id: Option<Option<Uuid>>`
  - `linked_submission_id: Option<Option<Uuid>>`
- **Behavior & Responses:**
  - `200 OK` (`TopicRequestView`).
  - Enforces non-draft `linked_event_id` (`published` for `scheduled`; `published`/`completed` for `fulfilled`), matching `submission.event_id == linked_event.id` and `speaker/approved` status when `linked_submission_id` is supplied, and clears `linked_event_id` / `linked_submission_id` when reverting to `'open' | 'archived' | 'hidden'`.
  - `400 validation_failed` on empty patch or mismatched event/submission; `409 invalid_state_transition` when attempting to resurrect a `'withdrawn'` topic to `'open'`/`'scheduled'` or linking a `'draft'`/`'cancelled'` event.

### 3.6. `API-21` Extension & New `AppError` Variants

1. **`API-21` (`POST /api/v1/events/{event_id}/speaker-submissions`):**
   - `CreateSubmissionParams`: add optional `#[serde(default)] pub source_topic_request_id: Option<Uuid>`.
   - `SpeakerSubmissionView`: add `pub source_topic_request_id: Option<Uuid>`.
   - Rejects unknown or `hidden` topic IDs with `400 validation_failed` (`"source_topic_request_id"`, `"topic_not_found"`) and non-`open` topic IDs with `409 topic_not_open` (`errors: { "status": topic.status }`).
2. **`AppError` (`src/errors.rs`):**
   - `TopicRequestLimitReached { limit: usize, window_days: i64 }` -> `409 topic_request_limit_reached` (*"Bạn đã đạt giới hạn tối đa 5 đề xuất chủ đề đang mở trong 30 ngày gần nhất."*)
   - `TopicNotVotable { status: String }` -> `409 topic_not_votable` (*"Chủ đề này hiện không mở bình chọn."*)
   - `TopicNotWithdrawable { status: String }` -> `409 topic_not_withdrawable` (*"Không thể rút chủ đề ở trạng thái hiện tại."*)
   - `TopicNotOpen { status: String }` -> `409 topic_not_open` (*"Chủ đề cộng đồng này đã được lên lịch hoặc không còn mở nhận diễn giả."*)

---

## 4. Frontend UX contract

1. **Public Navigation & Route ([`frontend/src/App.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/App.tsx#L39-L42), [`frontend/src/components/layout/AppShell.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/components/layout/AppShell.tsx#L47-L77)):**
   - Mount `<Route path="/topics" element={<TopicBankPage />} />` as a public route alongside `/events`.
   - Add `<NavLink to="/topics">` (`Lightbulb` icon) labeled **`"Kho chủ đề"`** in `AppShell.tsx` main `<nav>` for all visitors.
2. **`TopicBankPage.tsx` (`frontend/src/pages/public/TopicBankPage.tsx`):**
   - **Discovery & Search Bar:** Filter by `status` (`Tất cả nổi bật` [`open, scheduled, fulfilled`], `Đang mở nhận diễn giả` [`open`], `Đã lên lịch` [`scheduled`], `Đã tổ chức` [`fulfilled`], `Lưu trữ` [`archived`]; Admins also see `Đã ẩn` [`hidden`] and `Đã rút` [`withdrawn`]), `desired_format`, `tag`, `sort` (`Nhiều bình chọn nhất` / `Mới nhất`), `"Chủ đề của tôi"` toggle (when signed in), and debounced (`300ms`) Vietnamese search box using `hasMinSearchTermLength` (`>= 2` folded chars via [`frontend/src/lib/search.ts`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/lib/search.ts)).
   - **Propose Topic Modal (`ProposeTopicModal.tsx`):** Button `"Đề xuất chủ đề mới"`: guests see redirect CTA to `/login?redirect=/topics`; unverified users see verification prompt; verified users submit `title`, `description`, `desired_format`, and comma-separated `tags` (`API-162`).
   - **Demand Voting Button:** Shows live vote counter (`vote_count`) and accessible toggle button (`aria-pressed={topic.viewer_has_voted}`) firing `PUT /api/v1/topics/${topic.id}/vote` with `{ voted: !topic.viewer_has_voted }` (`API-163`), disabled on non-`open` topics.
   - **Claim as Speaker Flow (`ClaimTopicModal.tsx`):** On `open` topics, button **`"Nhận trình bày chủ đề này"`** opens `ClaimTopicModal`:
     - Fetches `GET /api/v1/events?status=published&sort=starts_at&page=1&page_size=50` and filters to events where `speaker_application_window.is_open && (max_speakers === null || approved_speaker_count < max_speakers)`.
     - Selecting an event navigates to `/events/${event.id}/apply?topic_request_id=${topic.id}`; if zero events have an open CFP, shows an informative `<Alert tone="info">` explaining that the topic remains open in the demand bank for upcoming events.
   - **Author & Admin Controls:** Authors see `"Rút chủ đề"` (`API-164` confirmation modal) on their own `open` topics; global Admins see `"Kiểm duyệt / Gắn sự kiện"` opening `AdminModerateTopicModal` (`API-165`) to transition status (`open`, `scheduled`, `fulfilled`, `archived`, `hidden`), attach a published/completed event + approved submission, or save `admin_note`.
3. **CFP Prefill Integration ([`frontend/src/pages/me/ApplyToSpeakPage.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/pages/me/ApplyToSpeakPage.tsx) & [`frontend/src/components/submissions/SubmissionForm.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/components/submissions/SubmissionForm.tsx)):**
   - `ApplyToSpeakPage.tsx` reads `searchParams.get('topic_request_id')`. When present, fetches `GET /api/v1/topics?id=${encodeURIComponent(topicId)}` (`API-161`) in parallel with `GET /api/v1/events/${eventId}`.
   - If found and `topic.status === 'open'`, pre-populates `SubmissionForm` (`topic_title`, `topic_description`, `tagsRaw`), renders an info callout linking back to `/topics` with a `"Hủy liên kết chủ đề"` button, and sends `source_topic_request_id` on `POST /api/v1/events/${eventId}/speaker-submissions` (`API-21`). If `topic.status !== 'open'`, renders a warning `<Alert tone="warning">` without blocking manual submission.
   - Clean up the two legacy inline `style={{ ... }}` attributes at `ApplyToSpeakPage.tsx:96, 101` into CSS classes (`narrow-page-stack`, `inline-back-link`) in [`frontend/src/styles/global.css`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/styles/global.css) so all modified TSX files stay 100% CSP-compliant (`style-src 'self'`).

---

## 5. File and interface map

| File | Planned change |
|---|---|
| `migration/src/m20261118_*_add_community_topic_bank.rs` & [`migration/src/lib.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/migration/src/lib.rs) | Enable `pg_trgm`, ensure `public.f_vn_fold(text)`, create `community_topic_requests` & `community_topic_votes` tables, indexes (`ix_*_title_vn_trgm`, `ix_*_tags_gin`, partial status/FK indexes), and `speaker_submissions.source_topic_request_pid`; register in `Migrator`. |
| [`deploy/postgres/harden.sql`](file:///C:/cmd-folder/fcaj-sharing/web-source/deploy/postgres/harden.sql) & [`tests/queue/db_roles.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/tests/queue/db_roles.rs) | Add `REVOKE DELETE ON community_topic_requests, community_topic_votes FROM app_runtime;` and `GRANT EXECUTE ON FUNCTION public.f_vn_fold(text) TO app_runtime;`; verify `DELETE` denial and `SELECT`/`INSERT`/`UPDATE` + `f_vn_fold` execution under live PostgreSQL 17. |
| `src/models/_entities/{community_topic_requests,community_topic_votes,speaker_submissions,events,users,prelude,mod}.rs` & [`src/app.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/app.rs) | Regenerate SeaORM entities; truncate `community_topic_votes` and `community_topic_requests` before `speaker_submissions`/`events`/`users` in `App::truncate`; mount `controllers::community_topics::routes()`. |
| [`src/settings.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/settings.rs) & `config/{development,test,production}.yaml` | Add `TopicBankSettings { max_open_requests_per_30d: 5, window_days: 30 }` with boot bounds checks. |
| [`src/authz/policies.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/authz/policies.rs), [`src/extractors/listing.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/extractors/listing.rs), & [`src/errors.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/errors.rs) | Add topic policy helpers + unit tests; ensure `fold_vn_search` & `parse_vn_search_patterns`; add `TopicRequestLimitReached`, `TopicNotVotable`, `TopicNotWithdrawable`, and `TopicNotOpen` error variants. |
| `src/models/{community_topic_requests,community_topic_votes}.rs` (new, exported in [`src/models/mod.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/mod.rs)) & [`src/models/events.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/models/events.rs) | Implement `TopicFormat`, `TopicStatus`, `before_save`, `FOR UPDATE`/`FOR SHARE` finders, `fulfill_scheduled_for_events_in_tx` (called from `events::Model::complete_past`), `reopen_scheduled_*_in_tx`, and vote-counter drift query. |
| `src/services/community_topics.rs`, `src/views/community_topics.rs`, `src/controllers/community_topics.rs` (new, exported in `mod.rs`) | Implement `API-161..165` (`list_topics`, `create_topic`, `vote_topic`, `withdraw_topic`, `admin_moderate_topic`), `TopicRequestView`, and controller routes. |
| [`src/services/speaker_submissions.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/speaker_submissions.rs), [`src/controllers/speaker_submissions.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/controllers/speaker_submissions.rs), [`src/views/speaker_submissions.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/views/speaker_submissions.rs), [`src/services/events.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/events.rs), & [`src/services/ops.rs`](file:///C:/cmd-folder/fcaj-sharing/web-source/src/services/ops.rs) | Add `source_topic_request_id` on `API-21` & `SpeakerSubmissionView`, auto-`scheduled` on `API-40`, auto-reopen on `API-25`/`API-34` (plus hook note for Wave 2 `API-93`), defensive unlink on `API-33`, and `topic_vote_counter_drift` in `ops::collect_snapshot`. |
| `tests/migration/tc_mig_community_topics.rs` & `tests/requests/community_topics.rs` | Migration `CHECK`/`ON DELETE SET NULL`/`f_vn_fold` index tests, `db_roles` verification, and end-to-end `API-161..165` + `API-21` → `API-40` → `complete_past` lifecycle, concurrency, and privacy tests. |
| `frontend/src/pages/public/TopicBankPage.tsx`, `frontend/src/components/topics/{ProposeTopicModal,ClaimTopicModal,AdminModerateTopicModal}.tsx`, [`frontend/src/pages/me/ApplyToSpeakPage.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/pages/me/ApplyToSpeakPage.tsx), [`frontend/src/components/layout/AppShell.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/components/layout/AppShell.tsx), [`frontend/src/App.tsx`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/App.tsx), [`frontend/src/types/api.ts`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/types/api.ts), [`frontend/src/lib/errors.ts`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/lib/errors.ts), & [`frontend/src/styles/global.css`](file:///C:/cmd-folder/fcaj-sharing/web-source/frontend/src/styles/global.css) | Implement `/topics` page, header link `"Kho chủ đề"`, voting/propose/claim/admin-moderation modals, `?topic_request_id=` prefill on `ApplyToSpeakPage.tsx`, CSP-clean CSS classes, and Vitest test suites. |

---

## 6. Implementation tasks

### Task 1: Schema migration, `f_vn_fold` / `pg_trgm`, `harden.sql`, `App::truncate`, and model/policy foundations

**Files:**
- Create: `migration/src/m20261118_*_add_community_topic_bank.rs`, `src/models/community_topic_requests.rs`, `src/models/community_topic_votes.rs`, `tests/migration/tc_mig_community_topics.rs`
- Modify: `migration/src/lib.rs`, `deploy/postgres/harden.sql`, `tests/queue/db_roles.rs`, `tests/migration/mod.rs`, `src/models/_entities/*`, `src/models/mod.rs`, `src/app.rs`, `src/settings.rs`, `config/{development,test,production}.yaml`, `src/authz/policies.rs`, `src/extractors/listing.rs`, `src/errors.rs`

- [ ] **Step 1: Write failing unit, migration, and DB-role tests** covering:
  - Pure policies in `src/authz/policies.rs` (`can_create_or_vote_topic`, `can_withdraw_topic`, `can_moderate_topics`) and `fold_vn_search` / `parse_vn_search_patterns` parity in `src/extractors/listing.rs` (NFC/NFD Vietnamese + `đ/Đ`, combining-mark-only rejection).
  - `tc_mig_community_topics`: verifies `ck_community_topic_requests_link_state`, `ck_community_topic_requests_vote_count`, `uq_community_topic_votes_topic_user`, `ON DELETE SET NULL` behavior on `linked_event_id`, and `public.f_vn_fold` trigram matching (`"rust seaorm"` / `"da nang"` matching `"Đà Nẵng"`).
  - `db_roles`: verifies `app_runtime` is denied `DELETE` on `community_topic_requests` and `community_topic_votes`, permitted `SELECT`/`INSERT`/`UPDATE`, and permitted `EXECUTE` on `public.f_vn_fold(text)`.
- [ ] **Step 2: Generate migration & entities, update `harden.sql`, `App::truncate`, `TopicBankSettings`, `policies.rs`, `listing.rs`, `errors.rs`, and topic models.**
- [ ] **Step 3: Run `cargo test --lib authz`, `cargo test --lib listing`, `cargo test --test mod migration::tc_mig_community_topics`, and `cargo test --test mod queue::db_roles`** and verify green.

### Task 2: Public & Member Topic Bank Endpoints (`API-161..164`) + `ops::collect_snapshot` Vote Drift Check

**Files:**
- Create: `src/services/community_topics.rs`, `src/views/community_topics.rs`, `src/controllers/community_topics.rs`, `tests/requests/community_topics.rs`
- Modify: `src/services/{mod,ops}.rs`, `src/views/mod.rs`, `src/controllers/mod.rs`, `src/app.rs`, `tests/requests/mod.rs`

- [ ] **Step 1: Write failing integration tests (`tests/requests/community_topics.rs`)** verifying:
  - `API-162`: active verified user creates topic (`201`, `vote_count: 0`, sanitized deduplicated tags `<= 8`); unverified user receives `403 email_not_verified`; suspended user receives `403 account_suspended`; guest receives `401`; 6th `open` topic within 30d returns `409 topic_request_limit_reached` (including concurrent parallel POST race test under `users FOR UPDATE`), while withdrawing one opens a slot again.
  - `API-163`: verified user upvotes (`200`, `vote_count: 1`, `viewer_has_voted: true`), idempotent `{ "voted": true }` stays `1`, `{ "voted": false }` decrements to `0`, empty body toggles, unverified user gets `403 email_not_verified`, voting on `scheduled`/`withdrawn` returns `409 topic_not_votable`, voting on `hidden` returns `404 not_found`, and `ops::collect_snapshot` reports `topic_vote_counter_drift == 0`.
  - `API-164`: author withdraws own `open` topic (`200`, idempotent repeat `200`); non-author receives `404 not_found` (`BL-06`); withdrawing `scheduled`/`fulfilled`/`archived` returns `409 topic_not_withdrawable`.
  - `API-161`: diacritic-insensitive search (`?q=da nang` finds `"Ứng dụng AI tại Đà Nẵng"`), tag/format/status filters, sorting (`-votes` vs `-created_at`), zero PII emails in JSON, `hidden` excluded for non-Admin (`403` if explicitly requested), and `?mine=true` returns caller's own `withdrawn` items while masking others' `withdrawn` items.
- [ ] **Step 2: Implement `services::community_topics`, `views::community_topics`, `controllers::community_topics` (`API-161..164`), and `topic_vote_counter_drift` in `ops.rs`.**
- [ ] **Step 3: Run `cargo test --test mod requests::community_topics` and `cargo test --test mod requests::ops_report`** and verify green.

### Task 3: Admin Moderation (`API-165`) & `API-33` Draft-Delete Safety

**Files:**
- Modify: `src/services/{community_topics,events}.rs`, `src/controllers/community_topics.rs`, `tests/requests/{community_topics,events_write}.rs`

- [ ] **Step 1: Write failing integration tests** verifying:
  - `API-165` (`PATCH /api/v1/admin/topics/{topic_id}`) rejects non-Admin callers (`403 forbidden`), transitions `open -> archived | hidden | scheduled`, validates `linked_event_id` is non-`draft` (`409` on draft/cancelled), validates optional `linked_submission_id` belongs to `linked_event_id` and is `speaker/approved`, keeps `admin_note` hidden from unrelated public viewers while visible to Admin & author, and rejects resurrecting `'withdrawn'` to `'open'`.
  - `API-33` (`events::delete`) cleanly deletes a `draft` event even if any `community_topic_requests` row referenced it (`linked_event_id` reset to `NULL` without requiring `DELETE` privilege on `community_topic_requests`).
- [ ] **Step 2: Implement `admin_moderate_topic` (`API-165`) and defensive reset in `events::delete` (`API-33`).**
- [ ] **Step 3: Run `cargo test --test mod requests::community_topics` and `cargo test --test mod requests::events_write`** and verify green.

### Task 4: Closed-Loop Lifecycle (`API-21` `source_topic_request_id`, `API-40`, `API-25`, `API-34`, `complete_past`)

**Files:**
- Modify: `src/controllers/speaker_submissions.rs`, `src/views/speaker_submissions.rs`, `src/services/{speaker_submissions,events}.rs`, `src/models/events.rs`, `tests/requests/community_topics.rs`, `tests/requests/speaker_submissions.rs`

- [ ] **Step 1: Write failing end-to-end lifecycle tests** verifying:
  - Submitting a speaker proposal (`API-21`) with valid `open` `source_topic_request_id` succeeds (`201`, `SpeakerSubmissionView.source_topic_request_id` populated) while leaving the topic `open` until approved; invalid/`hidden` `source_topic_request_id` returns `400 validation_failed`; non-`open` returns `409 topic_not_open`.
  - Approving that proposal (`API-40`) atomically transitions the topic `open → scheduled` with `linked_event_id` and `linked_submission_id` populated; approving a second competing proposal for the same topic still succeeds (`200`) without breaking the first link.
  - Withdrawing an approved proposal (`API-25`) or cancelling the linked event (`API-34`) automatically reopens the linked `scheduled` topic back to `open` (`linked_event_id = NULL`, `linked_submission_id = NULL`).
  - Running `events::Model::complete_past` when `ends_at <= now()` automatically transitions `scheduled → fulfilled` (`fulfilled_at` populated) in the same transaction.
- [ ] **Step 2: Implement `source_topic_request_id` in `API-21`, `open → scheduled` in `API-40`, `scheduled → open` in `API-25` & `API-34` (plus hook comment for Wave 2 `API-93`), and `scheduled → fulfilled` in `complete_past`.**
- [ ] **Step 3: Run `cargo test --test mod requests::community_topics`, `cargo test --test mod requests::speaker_submissions`, and `cargo test --test mod requests::events_write`** and verify green.

### Task 5: Frontend Topic Bank (`/topics`), Header Nav, Claim-to-Apply Prefill (`?topic_request_id=`), and CSP-Clean Modals

**Files:**
- Create: `frontend/src/pages/public/TopicBankPage.tsx`, `frontend/src/pages/public/TopicBankPage.test.tsx`, `frontend/src/components/topics/{ProposeTopicModal,ClaimTopicModal,AdminModerateTopicModal}.tsx`
- Modify: `frontend/src/types/api.ts`, `frontend/src/lib/errors.ts`, `frontend/src/App.tsx`, `frontend/src/components/layout/AppShell.tsx`, `frontend/src/pages/me/ApplyToSpeakPage.tsx`, `frontend/src/pages/me/ApplyToSpeakPage.test.tsx`, `frontend/src/styles/global.css`

- [ ] **Step 1: Consult `modern-web-guidance` skill first, then write failing Vitest tests** covering:
  - `AppShell` renders public `"Kho chủ đề"` `<NavLink to="/topics">`; `TopicBankPage` renders search/filter controls (`hasMinSearchTermLength`), topic cards with vote toggle (`API-163`), `ProposeTopicModal` (`API-162` + `topic_request_limit_reached` / `email_not_verified` copy), `ClaimTopicModal` (selecting an open-CFP published event -> `/events/:eventId/apply?topic_request_id=...`, plus empty-CFP alert when none are open), author `"Rút chủ đề"` (`API-164`), and Admin `"Kiểm duyệt / Gắn sự kiện"` (`API-165`), with **zero** inline `style={{}}` attributes.
  - `ApplyToSpeakPage`: reads `?topic_request_id=`, fetches `GET /api/v1/topics?id=...`, pre-fills `topic_title`/`topic_description`/`tags`, displays the linked topic banner with `"Hủy liên kết chủ đề"`, and passes `source_topic_request_id` on `POST /api/v1/events/:id/speaker-submissions` (`API-21`).
- [ ] **Step 2: Implement `TopicBankPage`, modals, `ApplyToSpeakPage` prefill + inline-style cleanup, `AppShell` nav link, TypeScript types, error mappings, and CSS classes in `global.css`.**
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

1. **Initial `vote_count = 0` & open-topic quota (`<= 5` `open` topics / 30 days via `API-162`):** New topics start at `0` votes (maintaining exact `vote_count == COUNT(active = true)` parity) and authors can immediately upvote or withdraw (`API-163` / `API-164`); withdrawn/scheduled/fulfilled topics do not count against the `5`-topic active quota. Confirm?
2. **Topic stays `open` while proposals are `pending` (`API-21` -> `API-40` -> `complete_past`):** Multiple speakers can submit proposals linked to the same `open` topic; the topic transitions `open → scheduled` only when an Admin approves a proposal (`API-40`), automatically reopens `scheduled → open` if that speaker withdraws (`API-25`), is revoked (`API-93`), or the event is cancelled (`API-34`), and transitions `scheduled → fulfilled` automatically inside `events::Model::complete_past`. Keep this lifecycle?
3. **Inline Admin moderation on `/topics` (`API-165`):** Instead of adding a separate Admin sidebar route, global Admins manage hidden/withdrawn filters, event/submission linking, and editorial archival directly via `AdminModerateTopicModal` on `/topics`. Confirm?
