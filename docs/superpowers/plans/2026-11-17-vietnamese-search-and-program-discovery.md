# Vietnamese Diacritic-Insensitive and Cross-Program Search Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `install.ps1`, or `docs/superpowers/plans/2026-11-17-ticket-check-in.md` during planning.

**Goal:** Make search across public event discovery (Cards + Calendar) and Admin management queues diacritic-insensitive for Vietnamese (including `đ`/`Đ` and both NFC/NFD keyboard encodings), index leading-wildcard `%...%` substring queries with PostgreSQL 17 trigram (`pg_trgm`) GIN expression indexes, and let visitors discover events by venue name, approved speaker name, talk topic, or technology tag without leaking unapproved proposals or private online meeting URLs.

**Architecture:** Introduce a superuser-free PostgreSQL 17 migration enabling the trusted `pg_trgm` extension (`trusted = true`, runnable by `NOSUPERUSER` `app_owner`) and defining a genuinely `IMMUTABLE PARALLEL SAFE STRICT` SQL function `public.f_vn_fold(text)` built on SQL-standard `normalize(lower($1), NFD)`, `translate(..., 'đłø', 'dlo')`, and combining-mark stripping (`[\u0300-\u036f]+`). Pair it with an identical zero-dependency Rust helper (`fold_vn_search` + `folded_ilike_pattern` in `src/extractors/listing.rs`) so `$1` is folded and length-checked (`>= 2` folded base chars) **before** SQL wildcard escaping, enabling direct `GIN (public.f_vn_fold(...) gin_trgm_ops)` index scans. Upgrade existing `q` filters (`API-14`, `API-30`, `API-43`, `API-66`) and add additive `q` filters to the remaining Admin rosters/queues (`API-36`, `API-38`, `API-52`) with matching debounced search inputs in the React SPA.

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17 (`pg_trgm` trusted extension + built-in `normalize(..., NFD)`), React 19, TypeScript, Vite, Vitest and Testing Library. Zero new Rust crates, zero new npm packages, zero new API endpoint IDs.

**Spec:** Finding 6 in `docs/superpowers/2026-11-17-feature-recommendations.md` and sections 1–6 below. Baseline references: `docs/SYSTEM_DESIGN.md` §8.6 (`API-14`, `API-16`, `API-30`, `API-36`), §8.9 (`API-38`), §8.10 (`API-43`), §8.12 (`API-52`), §19 (`API-66`), `deploy/postgres/{roles,harden}.sql`, `tests/queue/db_roles.rs`, `AGENTS.md`, and `.claude/skills/loco/SKILL.md`. All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **“Generate, then edit.”** Generate migration scaffolding via `cargo loco generate migration add_vietnamese_trgm_search`, register at `// inject-above` in `migration/src/lib.rs`, and run `cargo loco db migrate` (no new tables or entity columns are added, so `src/models/_entities/` stays untouched). Never edit already-applied migrations.
- **“Use the batteries.”** Add zero crates (`unicode-normalization`, `deunicode`, etc. are unnecessary — Rust `char` decomposition/mapping + PostgreSQL `normalize(..., NFD)` cover 100% of Vietnamese and Latin diacritics). Reuse `ValidQuery`, `single_line_opt`, `PageParams`, `fetch_page`, and `ilike_pattern`.
- **“Fat model, slim controller.”** Keep SQL filter composition on model/query builders (`src/models/events.rs`, `src/extractors/listing.rs`, and domain list queries) while controllers only parse query structs and format JSON views.
- **PostgreSQL 17 `app_owner` least-privilege constraint (CRITICAL):**
  1. `deploy/postgres/roles.sql` and `tests/queue/db_roles.rs` (`postgres17_role_boundaries_and_loco_queue_isolation_hold`) execute migrations as `app_owner` (`NOSUPERUSER NOCREATEDB NOCREATEROLE`, owner of the database and `public` schema).
  2. **Do NOT use `CREATE EXTENSION unaccent;`** in migrations: `unaccent` is **not** a trusted extension in PostgreSQL 17 (`superuser` required), is `STABLE` rather than `IMMUTABLE` (blocking direct expression indexes), and fails to fold Vietnamese `đ`/`Đ`.
  3. **`pg_trgm` IS a trusted extension (`trusted = true`)** in PostgreSQL 17, so `app_owner` can run `CREATE EXTENSION IF NOT EXISTS pg_trgm;` directly inside the migration without superuser rights. Explicitly grant `GRANT EXECUTE ON FUNCTION public.f_vn_fold(text) TO app_runtime;` in both the migration and `deploy/postgres/harden.sql`.
  4. Omit manual `BEGIN;` / `COMMIT;` inside raw SQL migration statements (SeaORM wraps migrations in a transaction) and start with `SET LOCAL lock_timeout = '5s';`. Note: `CREATE INDEX` (non-`CONCURRENTLY`) runs inside the SeaORM migration transaction on empty/small tables; document `CREATE INDEX CONCURRENTLY` runbook guidance if migrating multi-million-row tables in future releases.
- **Strict public authorization & anti-oracle guarantees on `API-14` (`GET /api/v1/events`):**
  1. Cross-program `EXISTS (...)` matching on `API-14` (and `API-30`) **must** require `ep.participation_type = 'speaker' AND ep.status = 'approved'`. Pending, rejected, or withdrawn speaker proposals (`topic_title`, `tags`, speaker `name`) must **never** match `q`, preventing unauthenticated probing of unapproved speaker submissions.
  2. Public/Admin event search may match `events.title` and `events.venue_name` (which is already public on `EventSummaryView`), **never** `events.online_url` (which is protected by `policies::can_view_online_url` and would otherwise leak private meeting links via substring oracle queries).
  3. Use `EXISTS (...)` rather than `LEFT JOIN` so multi-speaker events never produce duplicate rows or skewed `PageMeta.total` counts.
- **Windows local compilation note:** If `aws-lc-sys` fails when `CC=gcc` is set in the developer shell, run `Remove-Item Env:CC, Env:CXX -ErrorAction SilentlyContinue` in that shell before `cargo test` / `cargo clippy` (do not modify `install.ps1`).
- Future verification commands before completion: `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-17. Recheck before implementation.

| Existing file | Relevant current behavior |
|---|---|
| `deploy/postgres/roles.sql` & `deploy/postgres/harden.sql` | Defines `app_owner` (`NOSUPERUSER`, schema/DB owner) and `app_runtime` (DML-only runtime role). Tested against live PG 17 in `tests/queue/db_roles.rs`. |
| `src/extractors/listing.rs` (`ilike_pattern`, line 125) | Escapes `\`, `%`, `_` and wraps `%...%`, without diacritic folding or folded-length validation. |
| `src/models/events.rs` (`Model::find_list_page`, lines 470–539) | Implements `API-14` (`ListScope::Public`) and `API-30` (`ListScope::Own`) with `"events"."title" ILIKE $1 ESCAPE chr(92)` only. |
| `src/controllers/events.rs` (`EventListQuery`, lines 35–49) | Validates `q: Option<String>` via `single_line_opt` and `length(min = 2, max = 100)`. Reused by `src/controllers/admin_events.rs`. |
| `src/services/admin_users.rs` (`list`, lines 184–197) | `API-43` (`GET /api/v1/admin/users`) filters `"users"."name" ILIKE $1` OR `"users"."email" ILIKE $2` (accent-sensitive on Vietnamese names). |
| `src/services/waitlist.rs` (`admin_list`, lines 790–805) | `API-66` (`GET /api/v1/admin/waitlist`) filters `users.name`, `users.email`, and `events.title` via accent-sensitive `ILIKE`. |
| `src/controllers/admin_registrations.rs` & `src/services/participation.rs` (lines 1692–1850) | `API-52` (`GET /api/v1/admin/registrations`) and `API-36` (`GET /api/v1/admin/events/{event_id}/attendees`) have `status`/`sort` filters but no `q` search parameter yet. |
| `src/controllers/admin_speaker_submissions.rs` & `src/services/speaker_submissions.rs` (lines 1506–1565) | `API-38` (`GET /api/v1/admin/speaker-submissions`) has `event_id`/`status`/`sort` filters but no `q` search parameter yet. |
| `frontend/src/pages/public/EventsDiscoveryPage.tsx` & `frontend/src/lib/eventCalendar.ts` | Shares `q` across Cards and Calendar modes (`300ms` debounce, `MIN_CALENDAR_SEARCH_LENGTH = 2`), with placeholder `"Tìm sự kiện theo tiêu đề (tối thiểu 2 ký tự)..."`. |
| `frontend/src/pages/admin/{AdminRegistrationsQueuePage,AdminReviewQueuePage,AdminEventDetailPage}.tsx` | Render paginated Admin queues/rosters without a `q` search input (`AdminEventsPage`, `AdminUsersPage`, and `AdminWaitlistPage` already have `q` inputs). |

### Proposed product defaults (for user review)

1. **Zero new API IDs:** All backend changes upgrade existing `q` behavior (`API-14`, `API-30`, `API-43`, `API-66`) or add an optional backwards-compatible `q` query parameter (`API-36`, `API-38`, `API-52`). `API-84+` remain untouched for subsequent Wave 2 plans.
2. **Bidirectional Vietnamese folding (`"da nang"` ↔ `"Đà Nẵng"`):**
   - Both the indexed column expression and the incoming query term `q` are folded to lowercase base characters (`đ/Đ → d`, all 134 Vietnamese accented vowels/tones → `a/e/i/o/u/y`, NFD combining marks stripped).
   - Consequently, `"da nang"`, `"đà nẵng"`, `"ĐÀ NẴNG"`, and macOS NFD `"Đa\u0300 Nă\u0303ng"` all return the exact same matching rows.
3. **2-character minimum on *folded* search terms (`422 validation_failed`):**
   - To prevent combining-mark-only inputs (e.g., `"\u{0301}\u{0309}"`, which has 2 Unicode scalar values but folds to `""` → `'%%'`) or NFD 1-letter inputs (`"a\u{0301}"` = `"á"`) from bypassing the 2-character minimum, both backend (`parse_search_query`) and frontend (`hasMinSearchTermLength`) require **at least 2 folded characters** (`2..=100`).
4. **Public & Admin event discovery scope (`API-14` & `API-30`):**
   - Matches `events.title`, `events.venue_name`, **or** an `approved` speaker program item (`speaker_submissions.topic_title`, `speaker_submissions.tags`, or the approved speaker's `users.name`).
   - Does **not** match `events.description` or `speaker_submissions.topic_description` by default so short technology terms stay high-signal (avoiding noisy matches on boilerplate prose); `venue_address` and `online_url` are also excluded (`online_url` strictly for security).
5. **Email search preservation on Admin endpoints (`API-36`, `API-43`, `API-52`, `API-38`, `API-66`):**
   - Names, event titles, and talk titles match via `public.f_vn_fold(col) LIKE $folded_pattern ESCAPE chr(92)`, while `users.email` continues to match via `"users"."email" ILIKE $raw_pattern ESCAPE chr(92)` (using its own `GIN (lower(email) gin_trgm_ops)` index) so ASCII email substrings (`"@company.vn"`, `"user+tag"`) match with sub-millisecond trigram speed.

---

## 2. Database normalization & indexing contract

### 2.1. Forward migration (`add_vietnamese_trgm_search`)

```sql
SET LOCAL lock_timeout = '5s';

-- Trusted in PostgreSQL 13–17 (`trusted = true` in pg_trgm.control):
-- runnable by NOSUPERUSER database/schema owner `app_owner`.
CREATE EXTENSION IF NOT EXISTS pg_trgm WITH SCHEMA public;

-- Pure SQL IMMUTABLE Vietnamese + Latin diacritic folder:
-- 1. lower(input) folds uppercase ASCII, Vietnamese, and Latin letters (including Đ -> đ, Ł -> ł, Ø -> ø).
-- 2. normalize(..., NFD) canonically decomposes all 66 Vietnamese accented vowel pairs
--    (including stacked circumflex/breve/horn + tone marks) into base ASCII [aeiouy] + U+0300..U+036F marks.
-- 3. translate(..., 'đłø', 'dlo') maps stroke/slash letters that have no canonical NFD decomposition.
-- 4. regexp_replace(..., '[\u0300-\u036f]+', '', 'g') strips all combining diacritical marks.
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

-- Trigram GIN expression indexes for leading-wildcard (`%term%`) LIKE / ILIKE queries:
CREATE INDEX ix_events_title_vn_trgm
  ON events USING gin (public.f_vn_fold(title) public.gin_trgm_ops);

CREATE INDEX ix_events_venue_name_vn_trgm
  ON events USING gin (public.f_vn_fold(COALESCE(venue_name, '')) public.gin_trgm_ops);

CREATE INDEX ix_users_name_vn_trgm
  ON users USING gin (public.f_vn_fold(name) public.gin_trgm_ops);

CREATE INDEX ix_users_email_lower_trgm
  ON users USING gin (lower(email) public.gin_trgm_ops);

CREATE INDEX ix_speaker_submissions_topic_vn_trgm
  ON speaker_submissions USING gin (public.f_vn_fold(topic_title) public.gin_trgm_ops);
```

Down migration (`down` for local dev symmetry):
```sql
SET LOCAL lock_timeout = '5s';

DROP INDEX IF EXISTS ix_speaker_submissions_topic_vn_trgm;
DROP INDEX IF EXISTS ix_users_email_lower_trgm;
DROP INDEX IF EXISTS ix_users_name_vn_trgm;
DROP INDEX IF EXISTS ix_events_venue_name_vn_trgm;
DROP INDEX IF EXISTS ix_events_title_vn_trgm;
DROP FUNCTION IF EXISTS public.f_vn_fold(text);
```
*(Leave `pg_trgm` installed on `down` or `DROP EXTENSION IF EXISTS pg_trgm` only if unreferenced, matching PostgreSQL extension migration best practices.)*

### 2.2. Hardening (`deploy/postgres/harden.sql`)

Append an idempotent privilege grant so freshly re-applied `harden.sql` runs preserve runtime execution rights:
```sql
GRANT EXECUTE ON FUNCTION public.f_vn_fold(text) TO app_runtime;
```

### 2.3. Rust ↔ SQL folding parity (`src/extractors/listing.rs`)

Add deterministic search normalization helpers in `src/extractors/listing.rs`:

```rust
/// Fold Vietnamese and Latin diacritics to lowercase base characters, matching `public.f_vn_fold`
/// in PostgreSQL 17 across NFC and NFD inputs.
#[must_use]
pub fn fold_vn_search(input: &str) -> String { ... }

/// Validate a trimmed single-line search query (`2..=100` folded base characters) and return
/// `(folded_like_pattern, raw_lower_like_pattern)` with `\`, `%`, and `_` escaped for `ESCAPE chr(92)`.
///
/// # Errors
/// Returns `422 validation_failed` on field `"q"` (`code = "length"`) if the folded string has
/// fewer than 2 or more than 100 characters.
pub fn parse_vn_search_patterns(raw_q: &str) -> Result<(String, String), AppError> { ... }
```

- Why fold `$1` in Rust before `ilike_pattern`:
  1. Wildcard escaping (`\`, `%`, `_`) happens **after** Unicode folding, eliminating any interaction between escape backslashes and Unicode normalization.
  2. Combining-mark-only payloads (`"\u{0301}\u{0309}"`) fold to `""` (`len == 0 < 2`) and fail fast with `422 validation_failed` instead of turning into `'%%'`.
  3. SQL receives a plain bound string literal parameter (`public.f_vn_fold("events"."title") LIKE $1 ESCAPE chr(92)`), letting PostgreSQL's `pg_trgm` planner use `ix_events_title_vn_trgm` directly without evaluating a wrapper function on `$1`.

---

## 3. API & SQL query contracts

### 3.1. Public & Admin Event Listings (`API-14` `GET /api/v1/events`, `API-30` `GET /api/v1/admin/events`)

In `src/models/events.rs` (`Model::find_list_page`), when `filter.q` is `Some(q)`:
- Compute `(folded_pattern, _) = parse_vn_search_patterns(q)?` during `EventFilter::parse` (storing `folded_pattern: Option<String>` on `EventFilter` so `EventFilter::parse` validates `q` upfront alongside `status`, `from`/`to`, and `sort`).
- Filter `select` with:
  ```sql
  (
    public.f_vn_fold("events"."title") LIKE $1 ESCAPE chr(92)
    OR public.f_vn_fold(COALESCE("events"."venue_name", '')) LIKE $1 ESCAPE chr(92)
    OR EXISTS (
      SELECT 1
      FROM "event_participations" ep
      INNER JOIN "speaker_submissions" ss ON ss."participation_id" = ep."id"
      INNER JOIN "users" u ON u."id" = ep."user_id"
      WHERE ep."event_id" = "events"."id"
        AND ep."participation_type" = 'speaker'
        AND ep."status" = 'approved'
        AND (
          public.f_vn_fold(ss."topic_title") LIKE $1 ESCAPE chr(92)
          OR public.f_vn_fold(u."name") LIKE $1 ESCAPE chr(92)
          OR EXISTS (
            SELECT 1
            FROM unnest(ss."tags") AS tag
            WHERE public.f_vn_fold(tag) LIKE $1 ESCAPE chr(92)
          )
        )
    )
  )
  ```
- Note that `EventsCalendar.tsx` calls the exact same `GET /api/v1/events` (`API-14`) endpoint with `date_mode=overlap&from=...&to=...&q=...`, so **both Cards mode and Calendar mode automatically gain Vietnamese diacritic-insensitive & cross-program search**!

### 3.2. Upgraded existing Admin `q` endpoints (`API-43`, `API-66`)

1. **`API-43` (`GET /api/v1/admin/users`, `src/services/admin_users.rs`):**
   - Parse `(folded_pat, raw_lower_pat) = parse_vn_search_patterns(q)?`.
   - Predicate:
     ```sql
     (
       public.f_vn_fold("users"."name") LIKE $1 ESCAPE chr(92)
       OR lower("users"."email") LIKE $2 ESCAPE chr(92)
     )
     ```
2. **`API-66` (`GET /api/v1/admin/waitlist`, `src/services/waitlist.rs`):**
   - Parse `(folded_pat, raw_lower_pat) = parse_vn_search_patterns(q)?`.
   - Predicate:
     ```sql
     (
       public.f_vn_fold("users"."name") LIKE $1 ESCAPE chr(92)
       OR lower("users"."email") LIKE $2 ESCAPE chr(92)
       OR public.f_vn_fold("events"."title") LIKE $1 ESCAPE chr(92)
     )
     ```

### 3.3. Additive `q` on Admin review queues & event attendee roster (`API-36`, `API-38`, `API-52`)

All three accept optional `#[serde(default, deserialize_with = "single_line_opt")] #[validate(length(min = 2, max = 100, message = "q phải từ 2 đến 100 ký tự."))] pub q: Option<String>` plus `parse_vn_search_patterns`:

| Endpoint | Matched columns when `q` is present | Join / subquery strategy |
|---|---|---|
| **`API-36`** (`GET /api/v1/admin/events/{event_id}/attendees`) | Attendee `users.name` (folded) OR `lower(users.email)` | `INNER JOIN users ON users.id = event_participations.user_id` on `select` (`AttendeeSummary` event-wide status counts remain **unfiltered** by `q` so header capacity/seat badges stay accurate!). |
| **`API-52`** (`GET /api/v1/admin/registrations`) | Applicant `users.name` (folded), `lower(users.email)`, OR `events.title` (folded) | `INNER JOIN users ON users.id = event_participations.user_id` alongside existing `INNER JOIN events`. |
| **`API-38`** (`GET /api/v1/admin/speaker-submissions`) | `speaker_submissions.topic_title` (folded), `tags` (`unnest`, folded), speaker `users.name` (folded), `lower(users.email)`, OR `events.title` (folded) | Add `INNER JOIN users ON users.id = event_participations.user_id` and `INNER JOIN events ON events.id = event_participations.event_id` on `select` when `q` is `Some` (1:1 FKs, so zero row multiplication). |

---

## 4. Frontend UX contract

1. **Shared search helper (`frontend/src/lib/search.ts`):**
   - `foldVietnameseSearch(raw: string): string` — runs `raw.toLowerCase().normalize('NFD').replace(/[\u0300-\u036f]+/g, '').replace(/[đłø]/g, (c) => ({ đ: 'd', ł: 'l', ø: 'o' }[c] ?? c)).trim()`.
   - `hasMinSearchTermLength(raw: string, min = 2): boolean` — returns `Array.from(foldVietnameseSearch(raw)).length >= min` so NFD 1-character inputs (`"a\u0301"`) or combining marks never fire premature `422` API requests.
2. **Public discovery (`frontend/src/pages/public/EventsDiscoveryPage.tsx` & `frontend/src/lib/eventCalendar.ts`):**
   - Update `EventsDiscoveryPage.tsx` search input placeholder from `"Tìm sự kiện theo tiêu đề (tối thiểu 2 ký tự)..."` to `"Tìm theo tiêu đề, địa điểm, diễn giả hoặc chủ đề..."`.
   - Gate `query.q` dispatch and URL commit on `hasMinSearchTermLength(normalized)` (or `normalized.length === 0` to clear), preserving the raw user-typed accents in the URL `?q=Đà+Nẵng` so reload/share preserves readable Vietnamese text in the input box.
3. **Admin queues & rosters (`AdminEventsPage.tsx`, `AdminUsersPage.tsx`, `AdminWaitlistPage.tsx`, `AdminRegistrationsQueuePage.tsx`, `AdminReviewQueuePage.tsx`, `AdminEventDetailPage.tsx`):**
   - Use `hasMinSearchTermLength` on existing `AdminEventsPage`, `AdminUsersPage`, and `AdminWaitlistPage` search inputs.
   - Add consistent `300ms` debounced `<input type="search">` controls (with clear button and `page=1` reset) to:
     - `AdminRegistrationsQueuePage.tsx` (`placeholder="Tìm theo tên, email ứng viên hoặc sự kiện..."`, synced to `?q=...` on `API-52`).
     - `AdminReviewQueuePage.tsx` (`placeholder="Tìm theo chủ đề, thẻ, diễn giả hoặc sự kiện..."`, synced to `?q=...` on `API-38`).
     - `AdminEventDetailPage.tsx` Attendees tab (`placeholder="Tìm người tham dự theo tên hoặc email..."`, passed to `API-36`).

---

## 5. File and interface map

| File | Planned change |
|---|---|
| `migration/src/m20261117_*_add_vietnamese_trgm_search.rs` (generated) | Enable `pg_trgm`, create `IMMUTABLE` `public.f_vn_fold(text)`, grant execute to `app_runtime`, create 5 `GIN (... gin_trgm_ops)` indexes. |
| `migration/src/lib.rs` | Register new migration at `// inject-above`. |
| `deploy/postgres/harden.sql` | Add `GRANT EXECUTE ON FUNCTION public.f_vn_fold(text) TO app_runtime;`. |
| `tests/queue/db_roles.rs` | Verify `app_owner` migration + `app_runtime` `SELECT public.f_vn_fold('Đà Nẵng') = 'da nang'` succeeds under PostgreSQL 17 role isolation. |
| `src/extractors/listing.rs` | Add `fold_vn_search` and `parse_vn_search_patterns` (+ exhaustive Vietnamese NFC/NFD unit tests). |
| `src/services/events.rs` & `src/models/events.rs` | Store validated folded pattern on `EventFilter`; upgrade `Model::find_list_page` (`API-14`/`30`) with `f_vn_fold(title)`, `f_vn_fold(venue_name)`, and approved-only program `EXISTS` clause. |
| `src/services/admin_users.rs` | Upgrade `API-43` `q` search to `f_vn_fold(users.name)` + `lower(users.email)`. |
| `src/services/waitlist.rs` | Upgrade `API-66` `q` search to `f_vn_fold(users.name)`, `lower(users.email)`, and `f_vn_fold(events.title)`. |
| `src/controllers/admin_events.rs`, `src/controllers/admin_registrations.rs`, `src/services/participation.rs` | Add optional `q` (`2..=100`) to `AttendeeFilter` (`API-36`) and `AdminQueueFilter` (`API-52`). |
| `src/controllers/admin_speaker_submissions.rs`, `src/services/speaker_submissions.rs` | Add optional `q` (`2..=100`) to `AdminSubmissionsQuery` / `AdminSubmissionsFilter` (`API-38`). |
| `tests/requests/events.rs`, `tests/requests/admin_users.rs`, `tests/requests/waitlist.rs`, `tests/requests/registrations.rs`, `tests/requests/speaker_submissions.rs` | Integration tests for NFC/NFD Vietnamese folding, `đ/Đ`, approved-only speaker/topic/tag discovery, zero leakage of pending/rejected talks or `online_url`, wildcard escaping, and combining-mark `422` rejection. |
| `frontend/src/lib/search.ts` (new) & `frontend/src/lib/search.test.ts` (new) | Client-side `foldVietnameseSearch` and `hasMinSearchTermLength` helpers + Vitest unit suite. |
| `frontend/src/lib/eventCalendar.ts` & `frontend/src/pages/public/EventsDiscoveryPage.tsx` | Use `hasMinSearchTermLength` and updated discovery placeholder; extend `EventsDiscoveryPage.test.tsx`. |
| `frontend/src/pages/admin/{AdminEventsPage,AdminUsersPage,AdminWaitlistPage,AdminRegistrationsQueuePage,AdminReviewQueuePage,AdminEventDetailPage}.tsx` | Wire `hasMinSearchTermLength` + add debounced `q` search inputs to `AdminRegistrationsQueuePage`, `AdminReviewQueuePage`, and `AdminEventDetailPage` (+ Vitest coverage). |

---

## 6. Implementation tasks

### Task 1: PostgreSQL `pg_trgm` + `f_vn_fold` migration & PG 17 role-isolation test

**Files:**
- Create: `migration/src/m20261117_*_add_vietnamese_trgm_search.rs` (via `cargo loco generate migration add_vietnamese_trgm_search`)
- Modify: `migration/src/lib.rs`, `deploy/postgres/harden.sql`, `tests/queue/db_roles.rs`

- [ ] **Step 1: Write failing PG 17 role & SQL parity assertions** in `tests/queue/db_roles.rs` asserting that after `Migrator::up` (run as `NOSUPERUSER` `app_owner`) and `harden.sql`, `app_runtime` can evaluate `SELECT public.f_vn_fold('Chia Sẻ Kỹ Thuật Đà Nẵng — Lập Trình Rust')` → `'chia se ky thuat da nang — lap trinh rust'`, decomposes NFD `'Đa' || chr(768) || ' Nă' || chr(771) || 'ng'` → `'da nang'`, and sees the 5 `gin_trgm_ops` indexes in `pg_indexes`.
- [ ] **Step 2: Implement migration & `harden.sql` grant** per §2.1–2.2.
- [ ] **Step 3: Run `cargo loco db migrate` and `cargo test --test mod queue::db_roles`** and verify green.

### Task 2: Rust `fold_vn_search` & `parse_vn_search_patterns` with SQL parity test

**Files:**
- Modify: `src/extractors/listing.rs`

- [ ] **Step 1: Write unit & DB-parity tests** covering all 134 Vietnamese accented/stroke characters (uppercase & lowercase, NFC & NFD), international characters (`José`, `Łukasz`, `Søren`), SQL LIKE wildcards (`100%`, `a_b`, `c\d`), and combining-mark-only / 1-folded-char inputs (`"\u{0301}\u{0309}"`, `"a\u{0301}"`, `"đ"`) returning `422 validation_failed` (`field = "q"`, `code = "length"`), plus a DB test verifying `fold_vn_search(sample) == SELECT public.f_vn_fold(sample)` on the full Vietnamese pangram/alphabet table.
- [ ] **Step 2: Implement `fold_vn_search` and `parse_vn_search_patterns`** in `src/extractors/listing.rs` with zero external crates.
- [ ] **Step 3: Run `cargo test listing`** and confirm 100% green.

### Task 3: Event discovery diacritic-insensitive & cross-program search (`API-14` & `API-30`)

**Files:**
- Modify: `src/services/events.rs`, `src/models/events.rs`
- Test: `tests/requests/events.rs`

- [ ] **Step 1: Write failing integration tests in `tests/requests/events.rs`:**
  1. Unaccented `"da nang"` matches event titled `"Hội thảo Rust tại Đà Nẵng"`, and accented `"Đà Nẵng"` matches `"Hội thảo Đà Nẵng"` without false positives.
  2. Venue search: `"bitexco"` matches an `in_person`/`hybrid` event with `venue_name = "Tòa nhà Bitexco"`.
  3. Approved program discovery: searching `"nguyen van an"` (speaker name), `"async tokio"` (`topic_title`), or `"webassembly"` (`tags`) on `API-14` returns the published event when `ep.status = 'approved'`.
  4. **Security boundary tests:**
     - Pending, rejected, and withdrawn speaker submissions **never** match `q` on `API-14` (or `API-30`).
     - Substrings present **only** in `events.online_url` (e.g. `"secret-zoom-room-99"`) **never** match `q` on `API-14` or `API-30`.
     - An event with 3 approved speakers matching `"rust"` appears **exactly once** in `data` with `meta.total == 1`.
- [ ] **Step 2: Implement `EventFilter` pattern validation and `Model::find_list_page` SQL predicate** per §3.1.
- [ ] **Step 3: Run `cargo test --test requests events`** and verify green.

### Task 4: Admin search upgrades (`API-43`, `API-66`) and additive `q` (`API-36`, `API-38`, `API-52`)

**Files:**
- Modify: `src/services/admin_users.rs`, `src/services/waitlist.rs`, `src/controllers/admin_events.rs`, `src/controllers/admin_registrations.rs`, `src/services/participation.rs`, `src/controllers/admin_speaker_submissions.rs`, `src/services/speaker_submissions.rs`
- Test: `tests/requests/{admin_users,waitlist,registrations,speaker_submissions}.rs`

- [ ] **Step 1: Write failing request tests** for:
  - `API-43` (`GET /api/v1/admin/users?q=tran+thi+bich`): matches `"Trần Thị Bích"` and email substring `"bich@example.com"`.
  - `API-66` (`GET /api/v1/admin/waitlist?q=chia+se`): matches waitlisted row by folded `users.name` or `events.title`.
  - `API-36` (`GET /api/v1/admin/events/{id}/attendees?q=pham+duc`): filters `data` to `"Phạm Đức"` while keeping `summary` (`registered`, `pending`, `waitlisted`, `seats_remaining`) equal to the unfiltered event-wide counts.
  - `API-52` (`GET /api/v1/admin/registrations?q=le+hoang`) and `API-38` (`GET /api/v1/admin/speaker-submissions?q=kien+truc+he+thong`): filter accurately with deterministic pagination and `422` on 1-char/combining-only `q`.
- [ ] **Step 2: Implement filter parsing and SQL predicates** per §3.2–3.3.
- [ ] **Step 3: Run `cargo test`** across request suites and verify green.

### Task 5: Frontend search helper, public discovery polish & Admin queue search inputs

**Files:**
- Create: `frontend/src/lib/search.ts`, `frontend/src/lib/search.test.ts`
- Modify: `frontend/src/lib/eventCalendar.ts`, `frontend/src/pages/public/EventsDiscoveryPage.tsx`, `frontend/src/pages/public/EventsDiscoveryPage.test.tsx`, `frontend/src/pages/admin/{AdminEventsPage,AdminUsersPage,AdminWaitlistPage,AdminRegistrationsQueuePage,AdminReviewQueuePage,AdminEventDetailPage}.tsx` (+ Admin page tests)

- [ ] **Step 1: Write Vitest unit & component tests** for `foldVietnameseSearch` / `hasMinSearchTermLength` (including macOS NFD `"a\u0301"` and `"Đa\u0300"`), updated `EventsDiscoveryPage` placeholder & NFD debounce guard, and debounced `?q=` query syncing on `AdminRegistrationsQueuePage` and `AdminReviewQueuePage`.
- [ ] **Step 2: Implement `frontend/src/lib/search.ts` and wire public + Admin search inputs** per §4.
- [ ] **Step 3: Run full backend & frontend verification gates:**
  - `cargo fmt --all --check`
  - `cargo clippy --all-targets -- -D warnings`
  - `cargo test`
  - `npm.cmd --prefix frontend run lint`
  - `npm.cmd --prefix frontend test`
  - `npm.cmd --prefix frontend run build`

---

## 7. Completion criteria & review questions for user

Before authorizing implementation (or moving on to **Finding 7**), please confirm if these defaults look right:

1. **Superuser-free SQL Vietnamese folding (`pg_trgm` + `normalize(..., NFD)` + `translate('đłø', 'dlo')`):** Using PostgreSQL 17's built-in `normalize(..., NFD)` instead of `CREATE EXTENSION unaccent` lets `NOSUPERUSER` `app_owner` run migrations cleanly in `tests/queue/db_roles.rs` and `deploy/release.sh` while folding `đ/Đ` and supporting true `IMMUTABLE` GIN trigram indexes. Confirm this approach?
2. **Public event search fields (`API-14`):** Match `events.title`, `events.venue_name`, and **approved** speaker `topic_title` / `tags` / `users.name` (excluding long `description` bodies to avoid noisy matches, and strictly excluding unapproved proposals and `online_url`). Keep this field set?
3. **Unified Admin queue search (`API-36`, `API-38`, `API-52`):** Include the additive `q` parameter and debounced search bar on Admin Registrations Queue, Speaker Review Queue, and Event Detail Attendees tab as part of this plan?
