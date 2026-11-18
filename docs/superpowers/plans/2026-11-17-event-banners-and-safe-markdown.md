# Event Cover Banners and Safe Markdown Formatting Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `install.ps1`, or `docs/superpowers/plans/2026-11-17-ticket-check-in.md` during planning.

**Goal:** Give organizers 16:9 sanitized WebP cover banners on events (cards + detail hero) and rich, readable CommonMark formatting in event descriptions and speaker talk abstracts—without weakening `Content-Security-Policy`, introducing XSS/HTML-injection surfaces, or leaking draft assets.

**Architecture:**
1. **Event Cover Banners (`API-84..86`):** Generalize `src/services/avatar_codec.rs` (`image` + `moxcms` + shared process-wide `decode_semaphore`) to normalize `JPEG`/`PNG`/`WebP` uploads (`<= 5 MiB`, `>= 320x180`) into metadata-stripped sRGB lossless WebP (`<= 1280x720`). Store lifecycle rows in `event_banners` (`pending → active → retired`, fenced by `events.banner_version` + `If-Match: "banner-<N>"` + `Upload-Attempt-ID`, purged asynchronously by `event_banner_cleanup`). Serve public non-draft banners directly from same-origin `/api/v1/events/{event_id}/banner/{banner_id}` (`Cache-Control: public, max-age=86400, immutable`, compatible with `img-src 'self' blob:`) while gating `draft` banners to active Admins (`404` to others).
2. **Safe Markdown Formatting (`SafeMarkdown`):** Render `events.description` and `speaker_submissions.topic_description` via a zero-dependency, linear-time TypeScript CommonMark subset AST → React JSX renderer (`SafeMarkdown.tsx`) with **zero `dangerouslySetInnerHTML`**, raw HTML escaped as literal text, no `<img>` embeds (honoring `img-src 'self' blob:` and anti-tracking), soft-line-break preservation (`\n` → `<br />`) for backwards compatibility with existing plain-text events, accessible heading clamping (`<h3>`–`<h5>`), and strict `https:`/`mailto:` URL allowlisting.

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17, `image` 0.25, `moxcms` 0.8, `opendal` 0.58 (S3/MinIO), React 19, TypeScript, Vite, Vitest and Testing Library. Zero new Rust crates, zero new npm packages.

**Spec:** Finding 7 in `docs/superpowers/2026-11-17-feature-recommendations.md` and sections 1–6 below. Baseline references: `src/services/{avatars,avatar_codec}.rs`, `migration/src/m20261502_000001_user_avatars.rs`, `config/production.yaml` (CSP `img-src 'self' blob:`), `deploy/postgres/harden.sql`, `AGENTS.md`, and `.claude/skills/loco/SKILL.md`. All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **“Generate, then edit.”** Generate scaffolding via:
  - `cargo loco generate migration add_event_banners`
  - `cargo loco generate controller event_banners --api`
  - `cargo loco generate task event_banner_cleanup`
  Register at `// inject-above` / `// tasks-inject`, run `cargo loco db migrate` and `cargo loco db entities`, and never hand-edit `src/models/_entities/`. Never modify already-applied migrations.
- **“Use the batteries.”** Reuse `image`, `moxcms`, `opendal` (`RawS3` / `Loco` storage wrapper), `RequireAdmin`, `OptionalUser`, `begin_locking_tx`, and typed `AppSettings` (`settings.event_banners`). Add zero Rust crates and zero npm packages.
- **“Fat model, slim controller.”** Keep `event_banners` state-machine transitions and batch active-banner queries on `src/models/event_banners.rs`, shared codec limits in `src/services/avatar_codec.rs`, storage orchestration in `src/services/event_banners.rs`, and thin HTTP translation in `src/controllers/event_banners.rs`.
- **Draft deletion (`API-33`) + `REVOKE DELETE` safety (CRITICAL):**
  1. `deploy/postgres/harden.sql` revokes `DELETE` on asset tombstone tables (`REVOKE DELETE ON event_banners FROM app_runtime;`), while `src/services/events.rs::delete` (`API-33`) hard-deletes `draft` rows from `events`.
  2. To allow `DELETE FROM events` on drafts without FK violations **and** without losing S3 cleanup tombstones:
     - Store **both** `event_id BIGINT NULL REFERENCES events(id) ON DELETE SET NULL` and immutable `event_pid UUID NOT NULL` on `event_banners`.
     - Enforce `ck_event_banners_event_link`: `(status IN ('pending', 'active') AND event_id IS NOT NULL) OR (status = 'retired')`.
     - Inside `events::delete` (`API-33`), before `events::Entity::delete_by_id`, retire any `pending`/`active` `event_banners` for `g.event.id` (`status = 'retired'`, `retired_reason = 'event_deleted'`, `retired_at = now()`, `purge_after = now()`, `next_cleanup_at = now()`, `event_id = NULL`). `event_banner_cleanup` then purges `event-banners/<event_pid>/<banner_pid>.webp` from S3 asynchronously!
  3. Add `truncate_table(&ctx.db, event_banners::Entity).await?;` before `events::Entity` in `App::truncate` (`src/app.rs`).
- **CSP & XSS hard invariants:**
  1. Do **not** loosen `config/production.yaml`'s `Content-Security-Policy` (`img-src 'self' blob:` stays exact).
  2. Never use `dangerouslySetInnerHTML`, `innerHTML`, or `document.write` anywhere in `SafeMarkdown`.
  3. Reject or neutralize all non-`https:` / non-`mailto:` link schemes (including mixed-case/whitespace-obfuscated `javascript:`, `data:`, `vbscript:`, `blob:`, `http:`, and `//`).
- **Concurrent workspace file note:** Re-read `src/app.rs`, `frontend/src/pages/admin/AdminEventDetailPage.tsx`, and `migration/src/lib.rs` right before editing so any concurrent check-in (`API-70..72`) changes are preserved cleanly.
- Future verification commands before completion: `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-17. Recheck before implementation.

| Existing file | Relevant current behavior |
|---|---|
| `src/services/avatar_codec.rs` (lines 1–1055) | Validates single-part `file` (`JPEG`/`PNG`/`WebP` magic + framing + non-animated), decodes with `Limits` under process-wide `decode_semaphore`, converts ICC → sRGB via `moxcms`, strips metadata, and encodes lossless WebP (`<= 512x512`, `<= 2 MiB`). |
| `src/services/avatars.rs` & `src/controllers/avatars.rs` | Implements `If-Match` + `Upload-Attempt-ID` precondition fencing, `RawS3`/`Loco` storage upload without unsafe auto-retry, route-scoped `RequestBodyLimitLayer`, and scheduled cleanup. |
| `src/services/events.rs` (`delete`, line 510) | Hard-deletes `draft` events (`Entity::delete_by_id`), requiring `event_banners` to retire & unlink (`ON DELETE SET NULL`) cleanly. |
| `src/views/events.rs` & `src/controllers/{events,admin_events}.rs` | Builds `EventView`, `EventSummaryView`, `AdminEventView`, and `AdminEventSummaryView`; `summary_list` already batch-loads `waitlist_available` per page. |
| `config/production.yaml` (line 53) | Enforces `img-src 'self' blob:; style-src 'self'; script-src 'self'`. |
| `frontend/src/components/events/EventCard.tsx` | Text-only card linking to `/events/:id`; no cover banner slot yet. |
| `frontend/src/pages/public/EventDetailPage.tsx` (line 436) | Renders `event.description` and `program` `topic_description` as unformatted `white-space: pre-line` text. |
| `frontend/src/pages/admin/{AdminEventDetailPage,AdminEventFormPage}.tsx` | Manages event lifecycle and metadata without banner upload or Markdown preview. |

### Proposed product defaults (for user review)

1. **API numbering (`API-84..86`):** Following `API-01..69` (`main`), `API-70..72` (check-in), and `API-73..83` (Wave 1 Plans 2–5; Plan 6 used zero new IDs), this plan proposes **`API-84..86`**. Recheck the live API registry immediately before implementation.
2. **Banner dimensions, size & aspect ratio:**
   - Accepted upload formats: static single-frame `image/jpeg`, `image/png`, `image/webp` up to **`5 MiB`** (`5,242,880` bytes; route-scoped body cap `5,308,416` bytes on `PUT /api/v1/admin/events/{event_id}/banner` only, keeping all other routes at `1 MB`).
   - Accepted input dimensions: width `320..=4096`, height `180..=4096`, total pixels `<= 16,777,216` (`422 dimensions_out_of_range` otherwise).
   - Output normalization: EXIF orientation applied first, aspect-preserving downscale to fit within **`1280x720`** (never upscaled), sRGB ICC normalization, metadata stripped, lossless WebP (`<= 5 MiB` stored size cap so photographic 1280×720 lossless WebP never false-fails).
   - UI presentation: `aspect-ratio: 16 / 9` container with `object-fit: cover` + explicit `width`/`height` attributes (zero Cumulative Layout Shift, `CLS = 0`), plus a 16:9 live preview in the Admin uploader before saving.
3. **Editable event states for banners (`draft` & `published`):**
   - Admins can upload, replace, or remove banners while `event.status IN ('draft', 'published')` (matching `API-32` `events::update`). Mutations on `completed` or `cancelled` events return `409 invalid_state_transition`.
4. **Public caching vs. draft privacy on `API-86` (`GET /api/v1/events/{event_id}/banner/{banner_id}`):**
   - For `published`, `completed`, and `cancelled` events: unauthenticated GET allowed with `Cache-Control: public, max-age=86400, immutable` (safe because every upload mints a new UUID v4 `banner_id`; replacement immediately changes `banner.url` in `EventView`/`EventSummaryView`).
   - For `draft` events: requires active Admin via `OptionalUser` (`Cache-Control: private, no-store`, `Vary: Authorization`), returning `404` to guests and non-admin users.
5. **Zero-dependency CommonMark subset (`SafeMarkdown`):**
   - Supports: headings (`#`–`######` rendered safely as `<h3>`–`<h5>` so page `<h1>`/`<h2>` landmarks stay valid), bold (`**...**`), italic (`*...*`), strikethrough (`~~...~~`), inline code (`` `...` ``), fenced code blocks (` ```lang `), unordered (`-` / `*`) and ordered (`1.`) lists, blockquotes (`>`), horizontal rules (`---`), `[label](https://...)` / `[label](mailto:...)` links, bare `https://...` autolinks, and soft line breaks (`\n` → `<br />`).
   - Disallows: raw HTML (escaped as text), `<img>` / `![alt](url)` image embeds (rendered as safe link/text so zero external requests or CSP violations occur), and non-`https:`/`mailto:` URLs.

---

## 2. Database and codec contracts

### 2.1. Schema migration (`add_event_banners`)

```sql
SET LOCAL lock_timeout = '5s';

ALTER TABLE events
  ADD COLUMN banner_version BIGINT NOT NULL DEFAULT 0;

ALTER TABLE events
  ADD CONSTRAINT ck_events_banner_version_nonneg CHECK (banner_version >= 0) NOT VALID;
ALTER TABLE events
  VALIDATE CONSTRAINT ck_events_banner_version_nonneg;

CREATE TABLE event_banners (
  id                BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
  pid               UUID NOT NULL,
  event_id          BIGINT NULL REFERENCES events(id) ON DELETE SET NULL,
  event_pid         UUID NOT NULL,
  uploaded_by       BIGINT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
  attempt_id        UUID NOT NULL,
  object_key        VARCHAR(200) NOT NULL,
  status            VARCHAR(16) NOT NULL,
  retired_reason    VARCHAR(16),
  base_version      BIGINT NOT NULL,
  content_type      VARCHAR(32) NOT NULL,
  size_bytes        BIGINT NOT NULL,
  width             INTEGER NOT NULL,
  height            INTEGER NOT NULL,
  sha256            CHAR(64) NOT NULL,
  upload_expires_at TIMESTAMPTZ NOT NULL,
  activated_at      TIMESTAMPTZ,
  retired_at        TIMESTAMPTZ,
  purge_after       TIMESTAMPTZ,
  object_deleted_at TIMESTAMPTZ,
  next_cleanup_at   TIMESTAMPTZ,
  cleanup_attempts  INTEGER NOT NULL DEFAULT 0,
  created_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
  updated_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
  CONSTRAINT uq_event_banners_pid UNIQUE (pid),
  CONSTRAINT uq_event_banners_attempt UNIQUE (event_pid, attempt_id),
  CONSTRAINT uq_event_banners_object_key UNIQUE (object_key),
  CONSTRAINT ck_event_banners_status CHECK (status IN ('pending', 'active', 'retired')),
  CONSTRAINT ck_event_banners_event_link CHECK (
    (status IN ('pending', 'active') AND event_id IS NOT NULL)
    OR (status = 'retired')
  ),
  CONSTRAINT ck_event_banners_retired_reason CHECK (
    (status = 'retired' AND retired_reason IN ('failed', 'expired', 'replaced', 'removed', 'event_deleted'))
    OR (status <> 'retired' AND retired_reason IS NULL)
  ),
  CONSTRAINT ck_event_banners_metadata CHECK (
    base_version >= 0
    AND cleanup_attempts >= 0
    AND content_type = 'image/webp'
    AND size_bytes BETWEEN 1 AND 5242880
    AND width BETWEEN 1 AND 1280
    AND height BETWEEN 1 AND 720
    AND sha256 ~ '^[0-9a-f]{64}$'
  ),
  CONSTRAINT ck_event_banners_lifecycle CHECK (
    (
      status = 'pending'
      AND activated_at IS NULL
      AND retired_at IS NULL
      AND purge_after IS NULL
      AND object_deleted_at IS NULL
    )
    OR
    (
      status = 'active'
      AND activated_at IS NOT NULL
      AND retired_at IS NULL
      AND purge_after IS NULL
      AND object_deleted_at IS NULL
    )
    OR
    (
      status = 'retired'
      AND retired_at IS NOT NULL
      AND purge_after IS NOT NULL
      AND purge_after >= retired_at
      AND (object_deleted_at IS NULL OR object_deleted_at >= purge_after)
    )
  )
);

CREATE UNIQUE INDEX uq_event_banners_one_active
  ON event_banners (event_id)
  WHERE status = 'active' AND event_id IS NOT NULL;

CREATE UNIQUE INDEX uq_event_banners_one_pending
  ON event_banners (event_id)
  WHERE status = 'pending' AND event_id IS NOT NULL;

CREATE INDEX ix_event_banners_cleanup
  ON event_banners (status, purge_after, next_cleanup_at)
  WHERE object_deleted_at IS NULL;

CREATE INDEX ix_event_banners_pending_expiry
  ON event_banners (upload_expires_at)
  WHERE status = 'pending';
```

Hardening in `deploy/postgres/harden.sql`:
```sql
REVOKE DELETE ON event_banners FROM app_runtime;
```

### 2.2. Orientation-safe rectangular codec generalization (`src/services/avatar_codec.rs`)

Extract a reusable `ImageDecodeSpec` struct inside `src/services/avatar_codec.rs` used by both `normalize_avatar_blocking` (`512x512`, `32..=4096`, `2 MiB`) and `normalize_banner_blocking` (`1280x720`, min `320x180`, max `4096x4096`, `5 MiB`):
1. Validate container framing (`JPEG`/`PNG`/`WebP`, single-frame static only) and pre-decode memory/pixel limits against post-orientation dimensions (checking `(w, h)` after accounting for `Rotate90`/`Rotate270` so a `720x1280` EXIF-rotated landscape image satisfies `min_width = 320, min_height = 180`!).
2. Bound memory before orientation via `let bound = spec.output_max_width.max(spec.output_max_height); if img.width() > bound || img.height() > bound { img = img.resize(bound, bound, FilterType::CatmullRom); }`.
3. Apply `img.apply_orientation(orientation)`.
4. Enforce rectangular target bounds: `if img.width() > spec.output_max_width || img.height() > spec.output_max_height { img = img.resize(spec.output_max_width, spec.output_max_height, FilterType::CatmullRom); }`.
5. Convert ICC → sRGB 8-bit via `moxcms`, encode lossless WebP, verify `encoded.len() <= spec.max_output_bytes`, and compute SHA-256 hex—all gated by the shared `decode_semaphore`.

---

## 3. API contracts (`API-84..86` + `EventView` / `EventSummaryView` extensions)

### 3.1. Additive fields on `EventView` & `EventSummaryView` (`src/views/events.rs`)

Add to both `EventView` and `EventSummaryView` (automatically inherited by `AdminEventView` and `AdminEventSummaryView`):
```json
{
  "banner_version": "0",
  "banner": {
    "id": "018f0000-0000-7000-8000-000000000001",
    "url": "/api/v1/events/3f2e.../banner/018f...",
    "content_type": "image/webp",
    "width": 1280,
    "height": 720,
    "size_bytes": 412890,
    "updated_at": "2026-11-17T16:30:00Z"
  }
}
```
- `banner` is `null` when the event has no active banner.
- Never exposes S3 `object_key` (`event-banners/<event_pid>/<banner_pid>.webp`), `sha256`, or `uploaded_by`.
- Batch-resolved in 1 query (`event_banners::Model::find_active_for_events(&ctx.db, &event_ids)`) on `API-14` (`summary_list`) and `API-30` (`admin_events::index`).
- `GET /api/v1/admin/events/{event_id}` (or `GET /api/v1/events/{event_id}`) also includes `ETag: "banner-<N>"` when requested or `banner_version` in JSON so Admin clients always have the current precondition token.

### 3.2. New endpoints

| ID | Method & Path | Auth | Precondition & Body | Response & Errors |
|---|---|---|---|---|
| **`API-84`** | `PUT /api/v1/admin/events/{event_id}/banner` | `RequireAdmin` | `If-Match: "banner-<N>"` (required), `Upload-Attempt-ID: <uuid-v4>` (required), `multipart/form-data` single field `file` (`<= 5 MiB`). | `200 OK` `AdminEventView` + `ETag: "banner-<N+1>"`, `Cache-Control: no-store`. Errors: `404` missing event, `409 invalid_state_transition` (`completed`/`cancelled`), `409 concurrent_upload_in_progress`, `412 precondition_failed`, `413 payload_too_large`, `415 unsupported_media_type`, `422 validation_failed` (`dimensions_out_of_range` / `animated_image` / `mime_mismatch` / `invalid_image`), `428 precondition_required`. |
| **`API-85`** | `DELETE /api/v1/admin/events/{event_id}/banner` | `RequireAdmin` | `If-Match: "banner-<N>"` (required), empty body (`EnforceGlobalBodyLimit`). | `200 OK` `AdminEventView` + `ETag` (`"banner-<N+1>"` if removed, `"banner-<N>"` if already absent), `Cache-Control: no-store`. |
| **`API-86`** | `GET /api/v1/events/{event_id}/banner/{banner_id}` | `OptionalUser` | None | `200 OK` raw `image/webp` bytes (`X-Content-Type-Options: nosniff`, `Content-Disposition: inline; filename="event-banner.webp"`). Public events: `Cache-Control: public, max-age=86400, immutable`. Draft events: Admin-only (`Cache-Control: private, no-store`, `Vary: Authorization`; `404` for non-admin/guest). |

### 3.3. Lock order & upload flow (`API-84`, `API-85`, `API-33`)

- Lock order strictly respects `docs/SYSTEM_DESIGN.md` §5.6:
  1. `events FOR UPDATE`
  2. `users FOR SHARE` (Admin actor active check)
  3. `event_banners FOR UPDATE`
- Upload flow mirrors `src/services/avatars.rs` (3 short transactions with zero DB locks held across CPU decode or S3 network I/O):
  - **Tx 1 (Reserve):** Lock `events FOR UPDATE` → verify `draft`/`published` & `banner_version == expected_version` (or idempotent replay if `(event_pid, attempt_id)` already `active`) → expire stale `pending` row if `upload_expires_at <= now` → insert `pending` `event_banners` row.
  - **Outside DB lock:** Put normalized WebP bytes to `event-banners/<event_pid>/<banner_pid>.webp` via `RawS3` / `Loco` storage.
  - **Tx 2 (Activate or Retire on failure):** Lock `events FOR UPDATE` + `event_banners FOR UPDATE` → retire previous `active` row (`retired_reason = 'replaced'`, `purge_after = now() + grace`), mark new row `active`, increment `events.banner_version + 1`.

---

## 4. Safe Markdown & Frontend UX contract

### 4.1. `SafeMarkdown` AST & security contract (`frontend/src/lib/safeMarkdown.ts` + `frontend/src/components/ui/SafeMarkdown.tsx`)

1. **Pure AST → React JSX (zero HTML parsing/injection):**
   - Block nodes: `heading` (`level: 3 | 4 | 5`, mapping `#`/`##`/`###` → `<h3>`, `####` → `<h4>`, `#####`/`######` → `<h5>`), `paragraph`, `unordered_list`, `ordered_list`, `blockquote`, `code_block` (`language?: string`), `thematic_break`.
   - Inline nodes: `text`, `strong`, `emphasis`, `strikethrough`, `inline_code`, `link` (`href`, `children`), `line_break` (for single `\n` inside paragraphs).
2. **Strict link sanitizer (`sanitizeMarkdownHref`):**
   - Strip ASCII control/whitespace characters before parsing via `new URL(trimmed)`.
   - Allow **only** `url.protocol === 'https:'` or `url.protocol === 'mailto:'`.
   - Render allowed links with `<a href={safeHref} target="_blank" rel="noopener noreferrer">`. Disallowed schemes (`javascript:`, `data:`, `vbscript:`, `http:`, `file:`, relative paths) degrade harmlessly to plain text!
3. **Markdown image syntax (`![alt](url)`):**
   - Never renders `<img>` (preserving `config/production.yaml` `img-src 'self' blob:` and blocking tracking pixels). If `url` is valid `https:`, renders an explicit external text link `[Xem hình: <alt>](url)` (or plain text if invalid).
4. **Scoped typography CSS (`frontend/src/index.css` `.safe-markdown`):**
   - Clean vertical rhythm, subtle monospace pills/blocks (`var(--bg-muted)`, horizontal scroll on `<pre>`), styled `<blockquote>` left border, bullet/number indentation, and `overflow-wrap: anywhere` so long URLs never break mobile layouts.

### 4.2. Banner & Markdown UI integration

1. **`EventBannerImage.tsx` (`frontend/src/components/events/EventBannerImage.tsx`):**
   - Wraps a `16 / 9` `aspect-ratio` frame (`overflow: hidden`, subtle neutral background while loading).
   - Public non-draft events (`published` / `completed` / `cancelled`): native `<img src={banner.url} width={banner.width} height={banner.height} alt="" loading={priority ? 'eager' : 'lazy'} fetchPriority={priority ? 'high' : 'auto'} decoding="async" />`.
   - Draft events (`status === 'draft'`): fetches bytes with `Authorization: Bearer` into an object URL (`URL.createObjectURL`) and revokes on cleanup.
   - On `EventCard.tsx`: renders the 16:9 banner flush at the top of the card when `event.banner` is present (cards without a banner retain their clean compact layout).
   - On `EventDetailPage.tsx`: renders the 16:9 hero banner (`priority={true}`) at the top of the primary event card.
2. **`EventBannerManager.tsx` (`frontend/src/components/admin/EventBannerManager.tsx`):**
   - Embedded on `AdminEventDetailPage.tsx` (and in `edit` mode on `AdminEventFormPage.tsx`) when `event.status` is `draft` or `published`.
   - Supports file picker (`JPEG`/`PNG`/`WebP` `<= 5 MiB`), client-side dimension check (`>= 320x180`), live 16:9 preview before uploading, `If-Match` + `Upload-Attempt-ID` upload, `412` conflict refresh prompt, and 1-click Banner Removal.
3. **Write / Preview (`Soạn thảo` / `Xem trước`) Markdown tabs:**
   - Added to `AdminEventFormPage.tsx` (`description` textarea) and speaker proposal forms (`SubmitProposalPage.tsx` & `MySubmissionDetailPage.tsx` `topic_description` textarea) with a concise formatting hint (`Hỗ trợ định dạng Markdown: **đậm**, *nghiêng*, danh sách, mã nguồn và liên kết https://`).

---

## 5. File and interface map

| File | Planned change |
|---|---|
| `migration/src/m20261117_*_add_event_banners.rs` (generated) | Add `events.banner_version` + `event_banners` table, constraints, and partial/cleanup indexes. |
| `migration/src/lib.rs`, `deploy/postgres/harden.sql`, `src/app.rs` | Register migration; add `REVOKE DELETE ON event_banners FROM app_runtime;`; register `EventBannerCleanup` task & truncate `event_banners` before `events`. |
| `src/models/_entities/{events,event_banners,prelude,mod}.rs` | Regenerate via `cargo loco db entities`. |
| `src/models/event_banners.rs` | Lifecycle enums (`BannerStatus`, `BannerRetiredReason`), `object_key_for_pids` (`event-banners/<event_pid>/<banner_pid>.webp`), active/batch finders, draft-delete retirement helper. |
| `src/settings.rs` & `config/{development,test,production}.yaml` | Add `EventBannersSettings` (`enabled`, `max_size_bytes: 5_242_880`, `max_body_bytes: 5_308_416`, `min_width: 320`, `min_height: 180`, `max_dimension: 4096`, `output_max_width: 1280`, `output_max_height: 720`, `retired_grace_seconds`, scheduler entry for `event_banner_cleanup`). |
| `src/services/avatar_codec.rs` | Generalize rectangular `ImageDecodeSpec` (orientation-aware dimension checks + two-step bounded resize) shared by avatars and event banners. |
| `src/services/event_banners.rs` & `src/tasks/event_banner_cleanup.rs` | Upload/remove/fetch service + periodic S3 orphan/retired cleanup task. |
| `src/services/events.rs` | Retire & unlink `pending`/`active` `event_banners` inside `events::delete` (`API-33`) before deleting a `draft` event. |
| `src/controllers/event_banners.rs` | `API-84` (`PUT`), `API-85` (`DELETE`), `API-86` (`GET`) with route-scoped 5 MiB body limit on `PUT` only. |
| `src/views/events.rs` & `src/controllers/{events,admin_events}.rs` | Add `EventBannerView`, `banner_version`, and `banner` to `EventView` and `EventSummaryView`; batch-load active banners on list endpoints. |
| `frontend/src/types/api.ts` & `frontend/src/lib/api.ts` | Add `EventBannerView`, `banner_version`, `banner` on `EventView`/`EventSummaryView`, plus `uploadEventBanner`, `deleteEventBanner`, and draft blob helper. |
| `frontend/src/lib/safeMarkdown.ts` & `frontend/src/components/ui/SafeMarkdown.tsx` | Zero-HTML AST parser, strict URL sanitizer, and React renderer + `.safe-markdown` styles in `frontend/src/index.css`. |
| `frontend/src/components/events/{EventBannerImage,EventCard}.tsx` & `frontend/src/components/admin/EventBannerManager.tsx` | 16:9 zero-CLS banner display + Admin upload/preview/remove widget. |
| `frontend/src/pages/public/EventDetailPage.tsx`, `frontend/src/pages/admin/{AdminEventDetailPage,AdminEventFormPage}.tsx`, `frontend/src/pages/me/{SubmitProposalPage,MySubmissionDetailPage}.tsx`, `frontend/src/pages/admin/AdminSubmissionDetailPage.tsx` | Integrate hero banner, Admin banner manager, `SafeMarkdown` rendering, and Write/Preview tabs. |

---

## 6. Implementation tasks

### Task 1: Schema migration, entity regeneration, `harden.sql`, and settings

**Files:**
- Create: `migration/src/m20261117_*_add_event_banners.rs`
- Modify: `migration/src/lib.rs`, `deploy/postgres/harden.sql`, `src/models/_entities/*`, `src/models/event_banners.rs`, `src/models/mod.rs`, `src/settings.rs`, `config/*.yaml`, `src/app.rs`, `tests/queue/db_roles.rs`

- [ ] **Step 1: Write failing tests** for `EventBannersSettings` validation (`src/settings.rs`) and `app_runtime` `DELETE` denial on `event_banners` (`tests/queue/db_roles.rs`).
- [ ] **Step 2: Generate migration, apply SQL per §2.1, run `cargo loco db migrate` & `cargo loco db entities`, and implement `src/models/event_banners.rs` + `EventBannersSettings`.**
- [ ] **Step 3: Run `cargo test settings` and `cargo test --test mod queue::db_roles`** and verify green.

### Task 2: Orientation-safe rectangular codec in `avatar_codec.rs`

**Files:**
- Modify: `src/services/avatar_codec.rs`

- [ ] **Step 1: Write failing unit tests** in `src/services/avatar_codec.rs`:
  - `1920x1080` JPEG/PNG → normalized `1280x720` lossless sRGB WebP with EXIF stripped.
  - `1080x1920` JPEG with EXIF `Rotate90` → rotated and normalized to `1280x720` (not `405x720` and not rejected by `min_width = 320`!).
  - `640x360` PNG → stays `640x360` (never upscaled).
  - `200x200` image → rejected with `422 dimensions_out_of_range`.
  - Animated WebP / APNG / trailing-byte polyglot → rejected (`422`).
- [ ] **Step 2: Implement `ImageDecodeSpec` and `normalize_banner_blocking` / async semaphore wrapper** while keeping all existing `avatar_codec` tests green.
- [ ] **Step 3: Run `cargo test avatar_codec`** and verify 100% green.

### Task 3: Event banner service, `API-84..86`, `API-33` draft-delete hook, `EventView` batching & cleanup task

**Files:**
- Create: `src/services/event_banners.rs`, `src/controllers/event_banners.rs`, `src/tasks/event_banner_cleanup.rs`
- Modify: `src/services/events.rs`, `src/views/events.rs`, `src/controllers/{events,admin_events}.rs`, `src/app.rs`
- Test: `tests/requests/event_banners.rs` (registered in `tests/requests/mod.rs`)

- [ ] **Step 1: Write failing request & lifecycle tests in `tests/requests/event_banners.rs`:**
  1. `PUT /api/v1/admin/events/{id}/banner` (`API-84`) enforces `RequireAdmin`, `If-Match` (`428` missing, `400` malformed, `412` stale), `Upload-Attempt-ID` idempotency, `5 MiB` route-scoped body cap (`413` JSON error while JSON routes keep `1 MB` cap), and rejects `completed`/`cancelled` events (`409`).
  2. `API-14`, `API-15`, `API-30`, `API-31/32` include `banner_version` and `banner` (`EventBannerView`).
  3. `GET /api/v1/events/{id}/banner/{banner_id}` (`API-86`) serves `image/webp` with `Cache-Control: public, max-age=86400, immutable` on `published`/`completed`/`cancelled` events to guests, returns `404` to guests/non-admins on `draft` events, returns `200` (`private, no-store`) to Admins on `draft` events, and returns `404` once replaced or deleted via `API-85`.
  4. Hard-deleting a `draft` event (`API-33`) that has an active banner succeeds (`204`), transitions the banner row to `retired` (`retired_reason = 'event_deleted'`, `event_id = NULL`), and `event_banner_cleanup` deletes the S3 object.
- [ ] **Step 2: Implement `event_banners` service, controller, `events::delete` retirement hook, `EventView`/`EventSummaryView` batch loading, and `event_banner_cleanup` task.**
- [ ] **Step 3: Run `cargo test --test requests event_banners` and `cargo test --test requests events`** and verify green.

### Task 4: Zero-HTML `SafeMarkdown` parser, XSS/CSP test suite & UI integration

**Files:**
- Create: `frontend/src/lib/safeMarkdown.ts`, `frontend/src/lib/safeMarkdown.test.ts`, `frontend/src/components/ui/SafeMarkdown.tsx`, `frontend/src/components/ui/SafeMarkdown.test.tsx`
- Modify: `frontend/src/index.css`, `frontend/src/pages/public/EventDetailPage.tsx`, `frontend/src/pages/admin/{AdminEventFormPage,AdminSubmissionDetailPage}.tsx`, `frontend/src/pages/me/{SubmitProposalPage,MySubmissionDetailPage}.tsx`

- [ ] **Step 1: Write comprehensive Vitest security & formatting tests:**
  - Headings (`#` → `<h3>`), bold/italic/strikethrough, inline/fenced code, lists, blockquotes, soft `\n` breaks (plain-text backwards compatibility), and `https://` / `mailto:` links (`rel="noopener noreferrer" target="_blank"`).
  - **Adversarial XSS & CSP suite:** `<script>alert(1)</script>`, `<img src=x onerror=alert(1)>`, `[click](javascript:alert(1))`, `[click](JaVaScRiPt%0a:alert(1))`, `[click](data:text/html;base64,...)`, `[click](http://insecure.example)`, and `![tracker](https://evil.example/p.png)` produce **zero** `<script>`, **zero** `<img>`, **zero** unsafe `href`s, and finish 20,000-char pathological inputs in `<50ms`.
- [ ] **Step 2: Implement `safeMarkdown.ts`, `SafeMarkdown.tsx`, `.safe-markdown` CSS, read views, and `Soạn thảo` / `Xem trước` form tabs.**
- [ ] **Step 3: Run `npm.cmd --prefix frontend test`** and verify green.

### Task 5: Frontend `EventBannerImage` & `EventBannerManager` integration

**Files:**
- Create: `frontend/src/components/events/EventBannerImage.tsx`, `frontend/src/components/admin/EventBannerManager.tsx`, `frontend/src/components/admin/EventBannerManager.test.tsx`
- Modify: `frontend/src/types/api.ts`, `frontend/src/lib/api.ts`, `frontend/src/components/events/EventCard.tsx`, `frontend/src/pages/public/EventDetailPage.tsx`, `frontend/src/pages/admin/{AdminEventDetailPage,AdminEventFormPage}.tsx`

- [ ] **Step 1: Write Vitest tests** for `EventBannerImage` (direct `<img>` with `width`/`height` on `published` events vs Bearer `blob:` fetch on `draft` events), `EventCard` with/without `banner`, and `EventBannerManager` upload (`If-Match` + `Upload-Attempt-ID`), `412` conflict handling, and delete flow.
- [ ] **Step 2: Implement banner components and wire into public & Admin pages.**
- [ ] **Step 3: Run full verification gates:**
  - `cargo fmt --all --check`
  - `cargo clippy --all-targets -- -D warnings`
  - `cargo test`
  - `npm.cmd --prefix frontend run lint`
  - `npm.cmd --prefix frontend test`
  - `npm.cmd --prefix frontend run build`

---

## 7. Completion criteria & review questions for user

Before authorizing implementation (or moving on to **Finding 8**), please confirm if these defaults look right:

1. **Banner upload cap & dimensions (`5 MiB` upload, `320x180` min, normalized to `<= 1280x720` lossless sRGB WebP):** Fits 16:9 event cards and detail heroes with zero CLS while accommodating photographic lossless WebP output sizes. Confirm `5 MiB` / `1280x720`?
2. **Same-origin public caching + Admin-only draft banners (`API-86`):** Serving non-draft banners directly from `/api/v1/events/{event_id}/banner/{banner_id}` (`public, max-age=86400, immutable`) works with native `<img loading="lazy">` and zero `Content-Security-Policy` changes (`img-src 'self' blob:`), while `draft` banners stay Admin-gated (`404` to non-admins). Confirm?
3. **Zero-dependency React AST `SafeMarkdown` (with `\n` soft-break preservation and `https:`/`mailto:` link allowlist):** Keeps zero npm supply-chain additions, zero `dangerouslySetInnerHTML`, zero external `<img>` requests, and preserves line breaks on all existing plain-text events. Confirm this over adding `react-markdown`?
