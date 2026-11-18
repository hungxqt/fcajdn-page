# Public SEO, Social Link Unfurling (`OpenGraph` / `JSON-LD` `Event` Schema), `/sitemap.xml` & Dynamic Page Titles Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `install.ps1`, or `docs/superpowers/plans/2026-11-17-ticket-check-in.md` during planning.

**Goal:** Enable rich non-JS social link unfurling (`OpenGraph`, `Twitter Card`, `schema.org/Event` `JSON-LD`, and Wave 2 cover banner previews), search engine discovery (`GET /robots.txt` and `GET /sitemap.xml`), and descriptive Vietnamese dynamic page titles (`WCAG 2.4.2`) across all 28 SPA routes—without weakening `Content-Security-Policy`, leaking `draft` events or `events.online_url`, or adding any crate/npm dependencies.

**Architecture:** Zero database schema migration is required—reuse the existing `events` table (`ix_events_status_starts_at`, `uq_events_pid`) and conditionally read Wave 2's `event_banners` table via a zero-error `to_regclass('public.event_banners')` seam until Plan 7 is migrated:
1. **Boot-Cached SPA Shell & Axum Route Precedence (`GET /robots.txt`, `GET /sitemap.xml`, `GET /events/{event_id}`):** Parse and pre-split `frontend/dist/index.html` once in `Hooks::after_context` into an `Arc<SpaShellTemplate>` stored in `ctx.shared_store` (failing fast at boot in `Production`, while falling back cleanly to `frontend/index.html` or an embedded minimal shell in `Development`/`Test` when `frontend/dist` has not been built before `cargo test`). In `loco-rs = "=1.3.1"`, `AppRoutes::to_router` registers explicit `.route(...)` handlers **before** `StaticAssets::apply` attaches `.fallback_service(ServeDir("frontend/dist").fallback(ServeFile("frontend/dist/index.html")))`, and `deploy/nginx/nginx.conf.template` proxies `location /` directly to `http://api_upstream` without overriding `Cache-Control`. Consequently, these three read-only GET/HEAD routes execute in Axum under `SecureHeaders` while `/`, `/events`, `/events/{event_id}/apply`, `/admin/events/*`, and `/assets/*` continue falling through to `ServeDir`.
2. **Privacy-Preserving, CSP-Safe Event Head Enrichment (`GET /events/{event_id}`):** Enrich `<head>` **only** for public non-draft events (`status IN ('published', 'completed', 'cancelled')`), replacing the default SEO slot between `<!-- fcaj-seo:start -->` and `<!-- fcaj-seo:end -->` so `<head>` contains **exactly one** `<title>`, `<meta name="description">` (Vietnam `Asia/Ho_Chi_Minh` timestamp + public venue + linear-time Markdown-stripped snippet `<= 160` chars), `og:*`, `twitter:*`, `<link rel="canonical">`, and `<script type="application/ld+json">` (`schema.org/Event`). Invalid UUIDs, unknown UUIDs, and `status == 'draft'` UUIDs all return the **exact same** unmodified `default_html` (`200 OK`, `Cache-Control: no-cache`) with zero DB metadata—eliminating draft existence oracles for crawlers while allowing Admins opening `/events/<draft_uuid>` in a browser to boot the React SPA and preview the draft via Bearer JWT.
3. **Client-Side `WCAG 2.4.2` Dynamic Page Titles (`useDocumentTitle`):** Add a zero-dependency `frontend/src/lib/useDocumentTitle.ts` hook that updates the single canonical `<title>` via `document.title` (avoiding React 19 JSX `<title>` duplicate-tag hoisting pitfalls and avoiding initial hydration flicker on server-enriched `/events/:eventId` loads) across all 25 page components / 28 `<Route>` entries in `frontend/src/pages/**`, paired with default `<meta name="description">` and `OpenGraph`/`Twitter` tags in `frontend/index.html`.

**Tech Stack:** Existing Rust 1.95.0, Loco 1.3.1, Axum 0.8, SeaORM 2.0, PostgreSQL 17, `chrono` 0.4, `chrono-tz` 0.10.4, `serde` / `serde_json` 1, React 19.3, TypeScript 5.9, Vite 8.3, Vitest 5.1 and Testing Library. Zero new Rust crates, zero new npm packages, zero schema migrations.

**Spec:** Wave 3 **Finding 17** (corresponds to Rank #3 / item 16 in the Wave 3 architecture findings report; **zero new `/api/v1/*` API IDs**) and sections 1–7 below. Baseline references: `src/app.rs`, `src/models/events.rs`, `src/services/icalendar.rs`, `src/views/events.rs`, `config/{development,test,production}.yaml` (`Content-Security-Policy` & `static`), `deploy/nginx/nginx.conf.template`, `frontend/index.html`, `frontend/src/App.tsx`, `docs/superpowers/plans/2026-11-17-event-banners-and-safe-markdown.md` (Wave 2 Plan 7), `AGENTS.md`, and `.claude/skills/loco/SKILL.md`. All new contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `.claude/skills/loco/doctrine.md`.
- **“Generate, then edit.”** Scaffold the controller and request test wiring via `cargo loco generate controller seo` (no `--api`/`--html` flags per `.claude/skills/loco/recipes/endpoint.md`), then verify every registered route via `cargo loco routes`. Never hand-edit `src/models/_entities/`.
- **“Use the batteries.”** Add zero Rust crates and zero npm packages (no `pulldown-cmark`, no `quick-xml`, no `react-helmet-async`). Reuse `ctx.shared_store`, `AppSettings` (`settings.frontend_url` + `settings.seo`), `chrono_tz::Asia::Ho_Chi_Minh`, `serde_json`, and `views::common::rfc3339`. Never call `std::env::var` in handlers or services.
- **“Fat model, slim controller.”** Keep read-only SQL projections (`PublicEventSeoRow`, `ActiveBannerSeoRow`, `SitemapEventRow`, `Model::find_public_for_seo`, `Model::find_active_banner_for_seo`, `Model::list_public_for_sitemap`) on `src/models/events.rs`, pure escaping/Markdown-stripping/template-splitting/XML/JSON-LD builders in `src/services/seo.rs`, and thin HTTP handlers (`robots_txt`, `sitemap_xml`, `event_shell`) in `src/controllers/seo.rs`.
- **Hard security, CSP, and privacy invariants (CRITICAL):**
  1. **Zero `Content-Security-Policy` loosening (`config/production.yaml:53`):** Keep `default-src 'self'; script-src 'self'; worker-src 'self' blob:; connect-src 'self' ...; img-src 'self' blob:; style-src 'self'; ...` byte-for-byte unchanged (never add `'unsafe-inline'`, nonces, or hashes). Per **HTML Living Standard §4.12.1.1** ("prepare the script element") and **W3C CSP Level 3 §6.1.3**, `<script type="application/ld+json">` has a non-JavaScript MIME essence and is classified by browsers as an inert **data block**—browsers exit script preparation before running any CSP `script-src` inline check and fire **zero** `securitypolicyviolation` events.
  2. **Zero `<script>` breakout, HTML attribute injection, or XML injection:**
     - `serialize_safe_json_ld` serializes typed Rust structs with `serde_json::to_string` and then replaces `<` → `\u003c`, `>` → `\u003e`, `&` → `\u0026`, `\u{2028}` → `\u2028`, and `\u{2029}` → `\u2029`. Because the emitted JSON contains **zero `<` or `>` bytes**, HTML5 Script-data-state `</script>` breakout and `<!--<script>` double-escaped state transitions inside `event.title`, `description`, or `venue_name` are mathematically impossible while every RFC 8259 JSON / JSON-LD parser decodes the exact original Unicode text.
     - Every HTML `<title>`, `<meta content="...">`, and `<link rel="canonical" href="...">` value passes through `escape_html` (stripping ASCII control characters and escaping `&`, `<`, `>`, `"`, `'`).
     - Every `/sitemap.xml` `<loc>` and `<lastmod>` value passes through `escape_xml` (stripping XML 1.0 §2.2 forbidden control characters and escaping `&`, `<`, `>`, `"`, `'`).
  3. **Strict `draft` non-disclosure & Admin SPA compatibility:** On `GET /events/{event_id}`, invalid UUIDs, unknown UUIDs, **and** `status == 'draft'` UUIDs all return the **identical** unmodified `default_html` (`200 OK`, `Content-Type: text/html; charset=utf-8`, `Cache-Control: no-cache`) with zero DB metadata. Unauthenticated crawlers cannot distinguish a `draft` UUID from an unknown UUID, while an Admin navigating to `/events/<draft_uuid>` still boots the React SPA and loads the draft client-side via `GET /api/v1/events/{event_id}` (`OptionalUser` + Bearer JWT).
  4. **Zero `events.online_url` or PII disclosure (`ADR-022`):** `PublicEventSeoRow` does **not** select `online_url`, `cancellation_reason`, `speaker_id`, or `created_by` from PostgreSQL. In `JSON-LD`, `VirtualLocation.url` for `online` and `hybrid` events **always** points to canonical `{frontend_url}/events/{pid}`, never `online_url`. Client-side `useDocumentTitle` never interpolates user emails, query-string tokens (`?token=...`), `ticket_id` / `qr_payload`, or internal review notes into `document.title`.
  5. **Zero duplicate `<head>` tags:** `SpaShellTemplate` replaces the `<!-- fcaj-seo:start -->...<!-- fcaj-seo:end -->` slot in `frontend/dist/index.html` (with a deterministic tag-stripping fallback if comments were ever stripped) rather than appending a second `<title>` or duplicate `og:*` tags before `</head>`, ensuring social crawlers (Zalo, Facebook, Slack, Discord, Telegram, LinkedIn, Google) always read the event's metadata first while Vite's hashed `/assets/*` `<script type="module">` and `<link rel="stylesheet">` tags remain untouched.
- Future verification commands before completion: `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build`.

---

## 1. Verified baseline and scope

Inspected on 2026-11-18. Recheck before implementation.

| Existing file | Verified current behavior |
|---|---|
| `frontend/index.html` (lines 1–12) | Contains only `<html lang="vi">`, `<meta charset="UTF-8" />`, `<meta name="viewport" ... />`, and `<title>FCAJ DN</title>`—zero `<meta name="description">`, `og:*`, `twitter:*`, or canonical metadata. |
| `frontend/src/App.tsx` (lines 38–244) & `frontend/src/pages/**` (25 page files) | Defines 28 `<Route>` entries across public, auth, `/me/*`, `/settings/notifications`, and `/admin/*`; **zero** files update `document.title`, leaving every tab and screen-reader route announcement stuck on `"FCAJ DN"` (violating `WCAG 2.4.2 Page Titled`). |
| `config/production.yaml` (lines 47–68) | Sets strict `Content-Security-Policy` (`script-src 'self'; style-src 'self'; img-src 'self' blob:`), enables `static` (`uri: "/"`, `path: "frontend/dist"`, `fallback: "frontend/dist/index.html"`, `must_exist: true`), and disables `fallback` (`enable: false`). |
| `config/development.yaml` (lines 25–26) & `config/test.yaml` (lines 19–20) | Omit `static` (`enable: false` by default) and set `fallback.enable: false` so `/api/*` returns JSON `404` (`api_fallback_routes` in `src/app.rs:206-210`). |
| `loco-rs 1.3.1` (`app_routes.rs:300-309`, `static_assets.rs:111-144`, `middleware/mod.rs:140-153`) | `AppRoutes::to_router` mounts all `.route(...)` handlers **first**, then `StaticAssets::apply` attaches `.fallback_service(ServeDir::new("frontend/dist").fallback(ServeFile::new("frontend/dist/index.html")))`, and `SecureHeaders` wraps outside `StaticAssets` (so explicit Axum routes both win precedence over `StaticAssets` and receive all `SecureHeaders` including `Content-Security-Policy` and `ETag`). |
| `deploy/nginx/nginx.conf.template` (lines 74–76, 120–135) & `deploy/nginx/api-headers.conf` | Nginx does **not** mount `frontend/dist`; `Dockerfile:42` copies `frontend/dist` into the Rust `api` image, and Nginx `location /` proxies all non-`/api/*` requests to `http://api_upstream` under `limit_req zone=api` **without** `api-headers.conf` (preserving the Rust app's `Cache-Control` and `Content-Type` headers on `/robots.txt`, `/sitemap.xml`, and `/events/{event_id}`). |
| `deploy/smoke.sh` (lines 177–203) | Asserts `GET /` and `GET /events` return `200` containing `<!doctype html>` or `<div id="root">`, and `GET /api/v1/does-not-exist` returns `404` JSON `not_found`. |
| `src/models/events.rs` (lines 24–28) & `src/models/_entities/events.rs` | Defines `PUBLIC_STATUSES = ["published", "completed", "cancelled"]` and stores `pid`, `title`, `description`, `starts_at`, `ends_at`, `timezone`, `location_type`, `venue_name`, `venue_address`, `online_url`, `capacity`, `status`, and `updated_at` (indexed by `ix_events_status_starts_at`). |
| `docs/superpowers/plans/2026-11-17-event-banners-and-safe-markdown.md` | Wave 2 Plan 7 introduces `event_banners` (`pid`, `event_id`, `status = 'active'`, `width`, `height`, `content_type = 'image/webp'`) served publicly for non-draft events at `GET /api/v1/events/{event_id}/banner/{banner_id}` (`API-86`), plus CommonMark formatting in `events.description`. |
| `frontend/vite.config.ts` (lines 45–58) | Proxies `/api`, `/_ping`, and `/_health` to `http://localhost:5150` during local `vite` dev (`:5173`). |

### Proposed product defaults (for user review)

1. **Zero `/api/v1/*` API IDs:** Adds only standard public web/crawler routes `GET /robots.txt`, `GET /sitemap.xml`, and `GET /events/{event_id}` (with automatic Axum `HEAD` support on all three), avoiding any collision with Wave 1 (`API-73..83`), Wave 2 (`API-84..97`), Finding 14 (`API-98..101`), or Wave 3 (`API-102..112`).
2. **Unified brand suffix (`"— FCAJ Sharing"`):** Standardizes browser tab titles and OpenGraph `og:site_name` on **`FCAJ Sharing`** (replacing the bare placeholder `<title>FCAJ DN</title>` in `frontend/index.html` with `<title>FCAJ Sharing — Cộng đồng chia sẻ kỹ thuật</title>`, configurable via `settings.seo`).
3. **Cache headers tuned for deploy safety and crawler freshness:**
   - `GET /events/{event_id}`: `Cache-Control: no-cache` on **both** enriched public events and fallback default `index.html` responses (paired with Loco's built-in `ETag` middleware for `304 Not Modified` validation). This prevents browsers from caching stale hashed `/assets/index-*.js` references across `deploy/release.sh` rollouts, reflects title/schedule/cancellation/banner edits immediately on re-shares, and keeps `draft` vs `unknown` headers 100% identical.
   - `GET /sitemap.xml`: `Cache-Control: public, max-age=300` (5 minutes), bounded to `settings.seo.sitemap_max_events = 1000` public non-draft events (`published` prioritized first, then recent `completed`/`cancelled` by `starts_at DESC`).
   - `GET /robots.txt`: `Cache-Control: public, max-age=3600` (1 hour), including `Allow: /api/v1/events/*/banner/` above `Disallow: /api/` (RFC 9309 §2.2.2 longest-match rule) so Googlebot/Twitterbot/LinkedInBot can fetch public `og:image` banners while `/api/*`, `/admin/`, `/me/`, `/settings/`, `/verify-email`, `/reset-password`, `/forgot-password`, `/unsubscribe`, and `/account-suspended` stay disallowed.

---

## 2. Infrastructure routing precedence & backend domain contracts

### 2.1. Exact routing precedence across Nginx, Axum, Loco `StaticAssets` & Vite dev

| Request | Nginx (`nginx.conf.template`) | Axum (`AppRoutes` + `StaticAssets`) | Result |
|---|---|---|---|
| `GET /` | `location /` → `api_upstream` | No explicit route → `StaticAssets` `ServeDir("frontend/dist")` | Serves `frontend/dist/index.html` (`200 OK`, default SEO tags; `deploy/smoke.sh` step 7 stays green). |
| `GET /assets/index-*.js` | `location /` → `api_upstream` | No explicit route → `ServeDir("frontend/dist")` | Serves compiled JS/CSS bundle directly from disk. |
| `GET /events` | `location /` → `api_upstream` | 1 path segment does **not** match `/events/{event_id}` → `ServeDir` fallback | Serves `frontend/dist/index.html` (`200 OK`; `deploy/smoke.sh` step 8 stays green). |
| `GET /events/{event_id}` | `location /` → `api_upstream` (preserves app `Cache-Control`) | Matches explicit `controllers::seo::event_shell` (`GET` & `HEAD` only) | Public non-draft UUID → enriched `<head>` (`200 OK`, `no-cache`). Draft / unknown / invalid → unmodified `default_html` (`200 OK`, `no-cache`). |
| `GET /events/{event_id}/apply` | `location /` → `api_upstream` | 3 path segments do **not** match `/events/{event_id}` → `ServeDir` fallback | Serves `frontend/dist/index.html` (`200 OK`) so React mounts `ApplyToSpeakPage`. |
| `GET /admin/events/*` | `location /` → `api_upstream` | `/admin/...` does **not** match `/events/{event_id}` → `ServeDir` fallback | Serves `frontend/dist/index.html` (`200 OK`) so React mounts Admin pages. |
| `GET /api/v1/events/{event_id}` | `location /api/` → `api_upstream` (`no-store`) | Matches `controllers::events::show` (`API-15`) | Returns JSON `EventView` (`200` or `404`). |
| `GET /robots.txt` | `location /` → `api_upstream` | Matches explicit `controllers::seo::robots_txt` | Returns dynamic `text/plain; charset=utf-8` (`200 OK`, `public, max-age=3600`). |
| `GET /sitemap.xml` | `location /` → `api_upstream` | Matches explicit `controllers::seo::sitemap_xml` | Returns dynamic `application/xml; charset=utf-8` (`200 OK`, `public, max-age=300`). |
| `POST /events/{event_id}` | `location /` → `api_upstream` | Matches `/events/{event_id}` `MethodRouter` (`GET`/`HEAD` only) | Returns `405 Method Not Allowed` (`Allow: GET, HEAD`), matching `ServeFile` semantics. |

*(Local Vite dev note: In `frontend/vite.config.ts`, proxy `/robots.txt` and `/sitemap.xml` to `http://localhost:5150`, while leaving `/events/*` served by Vite's dev server so `@vite/client` HMR and `/src/main.tsx` module transforms continue working seamlessly.)*

### 2.2. Settings (`src/settings.rs` & `config/{development,test,production}.yaml`)

Add `#[serde(default)] pub seo: SeoSettings` to `AppSettings` (validated in `AppSettings::from_config`):

```yaml
seo:
  site_name: "FCAJ Sharing"
  default_title: "FCAJ Sharing — Cộng đồng chia sẻ kỹ thuật"
  default_description: "Khám phá, đăng ký tham dự và gửi đề xuất diễn giả cho các sự kiện chia sẻ kỹ thuật của cộng đồng FCAJ."
  sitemap_max_events: 1000
```

Validation invariants (`SeoSettings::validate`):
- `site_name.trim()` non-empty, `<= 80` chars, no ASCII control characters.
- `default_title.trim()` non-empty, `<= 120` chars, no ASCII control characters.
- `default_description.trim()` non-empty, `<= 200` chars, no ASCII control characters.
- `sitemap_max_events` in `1..=10_000` (well within the Sitemaps.org 50,000-URL limit).

### 2.3. Boot-cached `SpaShellTemplate` (`src/services/seo.rs` + `Hooks::after_context` in `src/app.rs`)

```rust
#[derive(Debug, Clone)]
pub struct SpaShellTemplate {
    /// Full unmodified HTML returned for draft, unknown, or invalid event IDs.
    default_html: Arc<str>,
    /// Everything in `index.html` before the replaceable SEO slot inside `<head>`.
    head_prefix: Arc<str>,
    /// Everything in `index.html` after the replaceable SEO slot (including Vite `/assets/*` tags and `</head><body>...`).
    head_suffix: Arc<str>,
}
```

1. **Boot loading policy (`SpaShellTemplate::load_for_boot(&ctx)` in `Hooks::after_context`):**
   - Resolve target path from `ctx.config.server.middlewares.static_assets.as_ref().map(|s| s.fallback.as_path())`, defaulting to `Path::new("frontend/dist/index.html")`.
   - When `ctx.environment == Environment::Production` or `static_assets.is_some_and(|s| s.enable && s.must_exist)`: read `target_path` strictly—missing file or missing `</head>` fails boot immediately with a descriptive error.
   - In `Development` and `Test`: try `frontend/dist/index.html`, then `frontend/index.html`, and finally `FALLBACK_DEV_INDEX_HTML` (an embedded constant carrying `<!-- fcaj-seo:start -->...<!-- fcaj-seo:end -->` and `<div id="root"></div>`), guaranteeing `cargo test` runs deterministically even in environments without a prior `npm run build`.
2. **Pre-splitting (`SpaShellTemplate::from_html`):**
   - Primary path: locate `<!-- fcaj-seo:start -->` and `<!-- fcaj-seo:end -->` inside `<head>...</head>` (ensuring `start < end < head_close`), setting `head_prefix = &raw[..start]` and `head_suffix = &raw[end + END_MARKER.len()..]`.
   - Markerless fallback (defensive against external HTML minifiers): strip existing `<title>...</title>`, `<meta name="description" ...>`, `<meta property="og:..." ...>`, `<meta name="twitter:..." ...>`, and `<link rel="canonical" ...>` inside `<head>`, and split right before Vite's `<script` / `<link rel="stylesheet"` / `</head>`, preserving all asset tags intact.

### 2.4. Read-only `events` & `event_banners` model queries (`src/models/events.rs`)

1. **`PublicEventSeoRow` & `Model::find_public_for_seo(db, pid)`:**
   - Queries **only** public columns (`id`, `pid`, `title`, `description`, `starts_at`, `ends_at`, `timezone`, `location_type`, `venue_name`, `venue_address`, `capacity`, `status`, `updated_at`)—**never** `online_url`, `cancellation_reason`, `speaker_id`, or `created_by`:
     ```sql
     SELECT id, pid, title, description, starts_at, ends_at, timezone,
            location_type, venue_name, venue_address, capacity, status, updated_at
       FROM events
      WHERE pid = $1
        AND status IN ('published', 'completed', 'cancelled')
     ```
2. **`ActiveBannerSeoRow` & `Model::find_active_banner_for_seo(db, event_id)` (Plan 7 compatibility seam):**
   - First checks `SELECT to_regclass('public.event_banners') IS NOT NULL AS present` (a ~0.02 ms catalog lookup that avoids PostgreSQL `42P01 undefined_table` parse errors and keeps PostgreSQL stderr logs 100% clean before Plan 7's migration runs).
   - When `present == true`, executes:
     ```sql
     SELECT pid, width, height, content_type
       FROM event_banners
      WHERE event_id = $1
        AND status = 'active'
      LIMIT 1
     ```
   - *(Once Wave 2 Plan 7 is merged, these two reads can optionally collapse into a single `LEFT JOIN event_banners ON event_banners.event_id = events.id AND event_banners.status = 'active'`.)*
3. **`SitemapEventRow` & `Model::list_public_for_sitemap(db, limit)`:**
   - Bounded, lock-free index-friendly query prioritizing active `published` events first, followed by recent `completed`/`cancelled` events:
     ```sql
     SELECT pid, updated_at
       FROM events
      WHERE status IN ('published', 'completed', 'cancelled')
      ORDER BY CASE WHEN status = 'published' THEN 0 ELSE 1 END ASC,
               starts_at DESC,
               id DESC
      LIMIT $1
     ```

### 2.5. Escaping, `O(n)` Markdown stripping & `JSON-LD` serialization (`src/services/seo.rs`)

1. **`escape_html(raw: &str) -> String`:**
   - Collapses `\r`, `\n`, `\t`, and strips other ASCII control characters (`0x00..=0x1F`, `0x7F`), then escapes `&` → `&amp;`, `<` → `&lt;`, `>` → `&gt;`, `"` → `&quot;`, `'` → `&#x27;`.
2. **`escape_xml(raw: &str) -> String`:**
   - Strips XML 1.0 §2.2 invalid characters and escapes `&` → `&amp;`, `<` → `&lt;`, `>` → `&gt;`, `"` → `&quot;`, `'` → `&apos;`.
3. **`strip_markdown_to_plain_text(raw: &str) -> String` (`O(n)` single-pass, zero regex backtracking):**
   - Handles all CommonMark constructs supported by Plan 7's `SafeMarkdown`: drops fenced code delimiter lines (` ``` ` / `~~~`) while keeping inner code text, strips ATX `#` heading prefixes/suffixes, leading `>` blockquote markers, `-`/`*`/`+`/`1.`/`1)` list prefixes, thematic-break-only lines (`---`, `***`, `___`), replaces `![alt](url)` with `alt` and `[label](url)` with `label` (discarding raw URLs), strips inline backticks and `**`/`__`/`*`/`_`/`~~` emphasis delimiters (preserving intra-word underscores like `event_participations`), strips raw `<...>` HTML tag tokens so literal tags never pollute social snippets, and collapses whitespace into single spaces.
4. **`build_event_meta_description(event: &PublicEventSeoRow) -> String` (`<= 160` Unicode chars):**
   - Formats `event.starts_at` in `chrono_tz::Asia::Ho_Chi_Minh` as `DD/MM/YYYY HH:MM` (matching `frontend/src/lib/format.ts`).
   - Builds public location label (`venue_name` for `in_person`, `"{venue_name} · Kết hợp"` for `hybrid`, `"Trực tuyến"` for `online`—never `online_url`) and prepends `"[Đã hủy] "` when `status == "cancelled"`.
   - Combines `"{status_prefix}{vn_time} · {location_label} — {plain_description}"` and truncates cleanly on a UTF-8 `char` / word boundary to **`<= 160` `chars().count()`** with `…` (`U+2026`), never slicing mid-codepoint on Vietnamese diacritics.
5. **`serialize_safe_json_ld<T: Serialize>(value: &T) -> Result<String, AppError>`:**
   - Serializes `value` via `serde_json::to_string` and replaces `<` → `\u003c`, `>` → `\u003e`, `&` → `\u0026`, `\u{2028}` → `\u2028`, `\u{2029}` → `\u2029`.

---

## 3. Public crawler & HTML shell HTTP contracts

### 3.1. `GET /robots.txt`

- **Response:** `200 OK`, `Content-Type: text/plain; charset=utf-8`, `Cache-Control: public, max-age=3600`.
- **Body (`{frontend_url}` trimmed of trailing `/`):**
  ```text
  User-agent: *
  Allow: /
  Allow: /api/v1/events/*/banner/
  Disallow: /api/
  Disallow: /admin/
  Disallow: /me/
  Disallow: /settings/
  Disallow: /verify-email
  Disallow: /reset-password
  Disallow: /forgot-password
  Disallow: /unsubscribe
  Disallow: /account-suspended

  Sitemap: https://events.example.com/sitemap.xml
  ```
  *(Extensibility note: When Wave 3 Plan 18 `API-106` public speaker avatars land, add `Allow: /api/v1/speakers/*/avatar/` alongside `Allow: /api/v1/events/*/banner/` and wire `useDocumentTitle` on `/speakers/:speakerId`.)*

### 3.2. `GET /sitemap.xml`

- **Response:** `200 OK`, `Content-Type: application/xml; charset=utf-8`, `Cache-Control: public, max-age=300`.
- **Body:** Valid XML 1.0 UTF-8 `<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">`:
  - First `<url>`: `<loc>{frontend_url}/events</loc>` (plus `<lastmod>` set to the maximum `updated_at` among returned public events when non-empty).
  - Subsequent `<url>` entries: one per public non-draft event returned by `list_public_for_sitemap` (`<= settings.seo.sitemap_max_events`), with `<loc>{frontend_url}/events/{pid}</loc>` and `<lastmod>{rfc3339(updated_at)}</lastmod>`—strictly excluding `draft` events.

### 3.3. `GET /events/{event_id}`

- **Response headers (all outcomes):** `200 OK`, `Content-Type: text/html; charset=utf-8`, `Cache-Control: no-cache` (plus `SecureHeaders` and `ETag` from Loco's middleware stack).
- **Fallback branch (`event_id` not a valid UUID, unknown UUID, or `status == 'draft'`):**
  - Returns `template.default_html()` byte-for-byte unchanged (`0` event fields, `0` status/header differences between `draft` and unknown UUID).
- **Enriched branch (`status IN ('published', 'completed', 'cancelled')`):**
  - Canonical URL: `canonical_url = "{frontend_url}/events/{event.pid}"`.
  - Title: `"{event.title} — {settings.seo.site_name}"` (prefixed with `"[Đã hủy] "` when `status == "cancelled"`).
  - Injects into the SEO slot:
    - `<title>{escaped_page_title}</title>`
    - `<meta name="description" content="{escaped_meta_description}" />`
    - `<link rel="canonical" href="{escaped_canonical_url}" />`
    - `<meta property="og:site_name" content="{escaped_site_name}" />`
    - `<meta property="og:locale" content="vi_VN" />`
    - `<meta property="og:type" content="website" />`
    - `<meta property="og:title" content="{escaped_page_title}" />`
    - `<meta property="og:description" content="{escaped_meta_description}" />`
    - `<meta property="og:url" content="{escaped_canonical_url}" />`
    - When `ActiveBannerSeoRow` is present (`banner_url = "{frontend_url}/api/v1/events/{event.pid}/banner/{banner.pid}"`):
      - `<meta property="og:image" content="{escaped_banner_url}" />`
      - `<meta property="og:image:type" content="{escaped_content_type}" />`
      - `<meta property="og:image:width" content="{banner.width}" />`
      - `<meta property="og:image:height" content="{banner.height}" />`
      - `<meta property="og:image:alt" content="{escaped_event_title}" />`
      - `<meta name="twitter:card" content="summary_large_image" />`
      - `<meta name="twitter:image" content="{escaped_banner_url}" />`
    - When no active banner exists: `<meta name="twitter:card" content="summary" />` (no broken `og:image`).
    - `<meta name="twitter:title" content="{escaped_page_title}" />`
    - `<meta name="twitter:description" content="{escaped_meta_description}" />`
    - `<script type="application/ld+json">{safe_json_ld}</script>` with `schema.org/Event`:
      - `@context`: `"https://schema.org"`, `@type`: `"Event"`
      - `name`: `event.title`, `description`: Markdown-stripped plain text (`<= 1000` chars)
      - `startDate`: `rfc3339(event.starts_at)`, `endDate`: `rfc3339(event.ends_at)`
      - `eventStatus`: `"https://schema.org/EventCancelled"` when `cancelled`, else `"https://schema.org/EventScheduled"`
      - `eventAttendanceMode` & `location`:
        - `in_person` → `"https://schema.org/OfflineEventAttendanceMode"` + `Place { name: venue_name, address: venue_address.unwrap_or(venue_name) }`
        - `online` → `"https://schema.org/OnlineEventAttendanceMode"` + `VirtualLocation { url: canonical_url }` (**never** `online_url`)
        - `hybrid` → `"https://schema.org/MixedEventAttendanceMode"` + `[Place, VirtualLocation { url: canonical_url }]` (**never** `online_url`)
      - `url`: `canonical_url`
      - `organizer`: `Organization { name: settings.seo.site_name, url: frontend_url }`
      - `maximumAttendeeCapacity`: `event.capacity`, `isAccessibleForFree`: `true`
      - `image`: `Some(vec![banner_url])` when active banner exists, omitted (`skip_serializing_if = "Option::is_none"`) otherwise.

---

## 4. Client-side `WCAG 2.4.2` dynamic page titles & `frontend/index.html` contract

### 4.1. `frontend/index.html` default metadata

Replace `<title>FCAJ DN</title>` in `frontend/index.html` with the sentinel-wrapped default SEO block:
```html
<!-- fcaj-seo:start -->
<title>FCAJ Sharing — Cộng đồng chia sẻ kỹ thuật</title>
<meta name="description" content="Khám phá, đăng ký tham dự và gửi đề xuất diễn giả cho các sự kiện chia sẻ kỹ thuật của cộng đồng FCAJ." />
<meta property="og:site_name" content="FCAJ Sharing" />
<meta property="og:locale" content="vi_VN" />
<meta property="og:type" content="website" />
<meta property="og:title" content="FCAJ Sharing — Cộng đồng chia sẻ kỹ thuật" />
<meta property="og:description" content="Khám phá, đăng ký tham dự và gửi đề xuất diễn giả cho các sự kiện chia sẻ kỹ thuật của cộng đồng FCAJ." />
<meta name="twitter:card" content="summary" />
<meta name="twitter:title" content="FCAJ Sharing — Cộng đồng chia sẻ kỹ thuật" />
<meta name="twitter:description" content="Khám phá, đăng ký tham dự và gửi đề xuất diễn giả cho các sự kiện chia sẻ kỹ thuật của cộng đồng FCAJ." />
<!-- fcaj-seo:end -->
```

### 4.2. `frontend/src/lib/useDocumentTitle.ts`

1. **Why imperative `document.title` over React 19 JSX `<title>` hoisting:** When static `index.html` (or `GET /events/{event_id}`) already provides a `<title>` node in `<head>`, React 19's `<title>` JSX hoisting appends a *second* `<title>` element—and per the HTML specification, `document.title` reads the **first** `<title>` in DOM order, leaving browser tabs stale or creating duplicate `<title>` elements. Imperative `document.title = formatDocumentTitle(pageTitle)` inside `useEffect` mutates the single canonical `<title>` node cleanly in all browsers and `jsdom`.
2. **Zero initial-load flicker on `/events/:eventId`:** `useDocumentTitle(pageTitle: string | null | undefined, options?: { preserveInitialServerTitleWhileLoading?: boolean })` preserves a server-injected `<title>` on the initial cold load while `pageTitle === null` (loading), while immediately setting `"Chi tiết sự kiện — FCAJ Sharing"` during subsequent client-side SPA navigations so a prior route's title never lingers while fetching.
3. **Formatting & privacy sanitization (`formatDocumentTitle`):** Strips ASCII control characters, collapses whitespace, caps dynamic segments at `120` Unicode characters with `…`, and appends `" — FCAJ Sharing"` (falling back to `DEFAULT_DOCUMENT_TITLE` when empty). Never accepts email addresses, tokens, or ticket secrets.

### 4.3. Complete Vietnamese Page Title Catalogue (all 28 routes / 25 page components)

| Route(s) in `App.tsx` | Page component | `document.title` (`WCAG 2.4.2`) |
|---|---|---|
| `/` → `/events` | `EventsDiscoveryPage.tsx` | `view === 'calendar'` ? `"Lịch sự kiện — FCAJ Sharing"` : `"Khám phá sự kiện — FCAJ Sharing"` |
| `/events/:eventId` | `EventDetailPage.tsx` | Loaded: `"${event.title} — FCAJ Sharing"` (`"[Đã hủy] ${event.title} — FCAJ Sharing"` if cancelled); Error: `"Không tìm thấy sự kiện — FCAJ Sharing"`; Loading (SPA nav): `"Chi tiết sự kiện — FCAJ Sharing"` |
| `/events/:eventId/apply` | `ApplyToSpeakPage.tsx` | Loaded: `"Đăng ký diễn giả: ${event.title} — FCAJ Sharing"`; Fallback: `"Đăng ký diễn giả — FCAJ Sharing"` |
| `/login` | `LoginPage.tsx` | `"Đăng nhập — FCAJ Sharing"` |
| `/register` | `RegisterPage.tsx` | `"Đăng ký tài khoản — FCAJ Sharing"` |
| `/verify-email` | `VerifyEmailPage.tsx` | `"Xác nhận email — FCAJ Sharing"` |
| `/forgot-password` | `ForgotPasswordPage.tsx` | `"Quên mật khẩu — FCAJ Sharing"` |
| `/reset-password` | `ResetPasswordPage.tsx` | `"Đặt lại mật khẩu — FCAJ Sharing"` |
| `/unsubscribe` | `UnsubscribePage.tsx` | `"Hủy nhận email thông báo — FCAJ Sharing"` |
| `/account-suspended` | `AccountSuspendedPage.tsx` | `"Tài khoản tạm khóa — FCAJ Sharing"` |
| `/me` & `/settings/notifications` | `AccountPage.tsx` | `pathname === '/settings/notifications'` ? `"Cài đặt thông báo — FCAJ Sharing"` : `"Tài khoản của tôi — FCAJ Sharing"` |
| `/me/email-ownership` | `EmailOwnershipConfirmPage.tsx` | `"Xác minh quyền sở hữu hộp thư — FCAJ Sharing"` |
| `/me/participations` & `/me/registrations` | `MyParticipationsPage.tsx` | `activeTab === 'submissions'` ? `"Đề xuất diễn giả của tôi — FCAJ Sharing"` : `"Tham gia của tôi — FCAJ Sharing"` |
| `/me/participations/:participationId/ticket` | `MyTicketPage.tsx` | Ready: `"Vé tham dự: ${ticket.event.title} — FCAJ Sharing"`; Fallback: `"Vé tham dự của tôi — FCAJ Sharing"` |
| `/me/submissions/:submissionId` | `MySubmissionDetailPage.tsx` | Loaded: `"${submission.topic_title} — Đề xuất của tôi — FCAJ Sharing"`; Fallback: `"Chi tiết đề xuất diễn giả — FCAJ Sharing"` |
| `/admin/events` | `AdminEventsPage.tsx` | `"Quản trị sự kiện — FCAJ Sharing"` |
| `/admin/events/new` & `/admin/events/:eventId/edit` | `AdminEventFormPage.tsx` | `mode === 'create'` ? `"Tạo sự kiện mới — FCAJ Sharing"` : (`originalEvent` ? `"Chỉnh sửa: ${originalEvent.title} — FCAJ Sharing"` : `"Chỉnh sửa sự kiện — FCAJ Sharing"`) |
| `/admin/events/:eventId` | `AdminEventDetailPage.tsx` | `event` ? `"Quản trị: ${event.title} — FCAJ Sharing"` : `"Chi tiết sự kiện quản trị — FCAJ Sharing"` |
| `/admin/check-in` | `AdminCheckInPage.tsx` | `"Điểm danh sự kiện (Check-in) — FCAJ Sharing"` |
| `/admin/registrations` | `AdminRegistrationsQueuePage.tsx` | `"Duyệt đăng ký tham dự — FCAJ Sharing"` |
| `/admin/registrations/:registrationId` | `AdminRegistrationDetailPage.tsx` | `registration` ? `"Đơn tham dự: ${registration.applicant.name} — FCAJ Sharing"` : `"Chi tiết đơn đăng ký — FCAJ Sharing"` |
| `/admin/waitlist` | `AdminWaitlistPage.tsx` | `"Quản lý danh sách chờ — FCAJ Sharing"` |
| `/admin/review` | `AdminReviewQueuePage.tsx` | `"Hàng chờ duyệt diễn giả — FCAJ Sharing"` |
| `/admin/submissions/:submissionId` | `AdminSubmissionDetailPage.tsx` | `submission` ? `"Duyệt diễn giả: ${submission.topic_title} — FCAJ Sharing"` : `"Chi tiết đề xuất diễn giả — FCAJ Sharing"` |
| `/admin/users` | `AdminUsersPage.tsx` | `"Quản lý người dùng — FCAJ Sharing"` |
| `/admin/users/:userId` | `AdminUserDetailPage.tsx` | `detail` ? `"Người dùng: ${detail.name} — FCAJ Sharing"` : `"Chi tiết người dùng — FCAJ Sharing"` |
| `/admin/notifications` | `AdminNotificationsPage.tsx` | `"Thông báo email — FCAJ Sharing"` |
| `/admin/settings` | `AdminSettingsPage.tsx` | `"Cài đặt hệ thống — FCAJ Sharing"` |
| `*` | `NotFoundPage.tsx` | `"Không tìm thấy trang — FCAJ Sharing"` |

---

## 5. File and interface map

| File | Planned change |
|---|---|
| `src/settings.rs` & `config/{development,test,production}.yaml` | Add `SeoSettings` (`site_name`, `default_title`, `default_description`, `sitemap_max_events`) + boot validation and unit tests. |
| `src/models/events.rs` | Add `PublicEventSeoRow`, `ActiveBannerSeoRow`, `SitemapEventRow`, `find_public_for_seo`, `find_active_banner_for_seo` (`to_regclass('public.event_banners')` seam), and `list_public_for_sitemap`. |
| `src/services/seo.rs` (new, exported in `src/services/mod.rs`) | Implement `SpaShellTemplate` (boot loader + pre-splitter), `escape_html`, `escape_xml`, `strip_markdown_to_plain_text`, `build_event_meta_description`, `serialize_safe_json_ld`, `render_event_shell`, `render_robots_txt`, and `render_sitemap_xml` + comprehensive unit tests. |
| `src/controllers/seo.rs` (generated via `cargo loco generate controller seo`, registered in `src/controllers/mod.rs` & `src/app.rs`) | Expose `GET /robots.txt`, `GET /sitemap.xml`, and `GET /events/{event_id}` with exact `Content-Type` and `Cache-Control` headers; cache `Arc<SpaShellTemplate>` in `ctx.shared_store` inside `Hooks::after_context`. |
| `tests/requests/seo.rs` (registered in `tests/requests/mod.rs`) | End-to-end HTTP, privacy, XSS/CSP, `StaticAssets` coexistence, and `event_banners` seam tests. |
| `frontend/index.html` & `frontend/vite.config.ts` | Add sentinel-wrapped default SEO/OpenGraph/Twitter `<meta>` block to `frontend/index.html`; proxy `/robots.txt` and `/sitemap.xml` in `vite.config.ts` dev server. |
| `frontend/src/lib/useDocumentTitle.ts` & `frontend/src/lib/useDocumentTitle.test.tsx` | Implement zero-dependency `useDocumentTitle` + `formatDocumentTitle` and unit/component tests (including cold-load server-title preservation, SPA navigation updates, control-char stripping, and truncation). |
| `frontend/src/pages/**` (all 25 page files) & `frontend/src/App.titles.test.tsx` | Wire `useDocumentTitle` across every public, auth, `/me`, and `/admin` route per §4.3, plus route-transition Vitest suite verifying `WCAG 2.4.2` coverage and zero `securitypolicyviolation` listeners. |

---

## 6. Implementation tasks

### Task 1: `SeoSettings`, pure-Rust escaping, Markdown stripping, `SpaShellTemplate` & `JSON-LD` unit suite

**Files:**
- Modify: `src/settings.rs`, `config/{development,test,production}.yaml`, `src/services/mod.rs`
- Create: `src/services/seo.rs`

- [ ] **Step 1: Write failing unit tests** in `src/settings.rs` and `src/services/seo.rs`:
  - `SeoSettings::validate` rejects empty strings, control characters, and `sitemap_max_events == 0` or `> 10_000`.
  - `strip_markdown_to_plain_text` + `build_event_meta_description` strips headings, bold/italic/strikethrough, `[label](https://...)` links, `![alt](https://...)` images, blockquotes, lists, fenced code blocks, and raw `<tag>` tokens in `O(n)` time, formats `Asia/Ho_Chi_Minh` time, and truncates multi-byte Vietnamese UTF-8 safely at `<= 160` chars without `\u{FFFD}`.
  - **Adversarial XSS & `<script>` breakout tests:** `event.title = "</script><script>alert(1)</script>\"'&"` and `description = "<!--<script>evil()</script>-->"` produce **zero** unescaped `<` or `>` inside `<script type="application/ld+json">...</script>`, round-trip cleanly through `serde_json::from_str`, escape all `<title>`/`<meta>` attributes, and replace (never duplicate) the `<!-- fcaj-seo:start -->...<!-- fcaj-seo:end -->` block while preserving Vite `/assets/index-hash.js` tags (both with and without comment sentinels).
- [ ] **Step 2: Implement `SeoSettings` and `src/services/seo.rs`.**
- [ ] **Step 3: Run `cargo test settings` and `cargo test services::seo`** and verify 100% green.

### Task 2: Model SEO queries, `controllers::seo`, boot shell caching & HTTP/StaticAssets integration tests

**Files:**
- Generate & edit: `src/controllers/seo.rs`, `tests/requests/seo.rs`
- Modify: `src/models/events.rs`, `src/controllers/mod.rs`, `src/app.rs`, `tests/requests/mod.rs`

- [ ] **Step 1: Scaffold controller via `cargo loco generate controller seo` and write failing request tests in `tests/requests/seo.rs`:**
  1. **Public statuses (`published`, `completed`, `cancelled`) across `in_person`, `online`, and `hybrid`:** `GET /events/{pid}` returns `200 OK` (`text/html; charset=utf-8`, `Cache-Control: no-cache`) with single `<title>`, `og:*`, `twitter:*`, `<link rel="canonical">`, valid `schema.org/Event` `JSON-LD` (`EventScheduled` vs `EventCancelled`, `Offline`/`Online`/`MixedEventAttendanceMode`), and **never** contains `online_url` (`"secret-room-url"`) or `cancellation_reason` anywhere in the HTML.
  2. **Strict `draft` / unknown / invalid equivalence:** `GET /events/{draft_pid}`, `GET /events/00000000-0000-4000-8000-000000000000`, and `GET /events/not-a-uuid` all return `200 OK` with **byte-for-byte identical** `default_html` and headers, leaking zero characters of the draft's title or venue.
  3. **Plan 7 `event_banners` seam:** Without `event_banners`, `GET /events/{pid}` succeeds with `twitter:card="summary"`, omits `og:image`, and logs zero SQL errors; when an active `event_banners` row exists (tested via temporary/fixture table or Plan 7 schema), emits `og:image`, `og:image:width`, `og:image:height`, `twitter:card="summary_large_image"`, and `JSON-LD` `image` pointing to `{frontend_url}/api/v1/events/{pid}/banner/{banner_pid}`.
  4. **`GET /robots.txt` & `GET /sitemap.xml`:** Verifies all required `Allow`/`Disallow`/`Sitemap` directives, valid XML 1.0 UTF-8 `<urlset>`, inclusion of `/events` + `published`/`completed`/`cancelled` events with XML-escaped `<loc>` and `<lastmod>`, exclusion of `draft` events, `sitemap_max_events` cap, and `Cache-Control` headers.
  5. **Routing coexistence with `StaticAssets` & `SecureHeaders`:** Mounts a temporary `dist/` fixture with `StaticAssets` + production `SecureHeaders` enabled and verifies `GET /`, `GET /events`, `GET /events/{pid}/apply`, `GET /admin/events/{pid}`, and `GET /assets/app.js` fall through to `ServeDir`, `GET /api/v1/does-not-exist` still returns `404` JSON `not_found`, and `GET /events/{pid}` carries the exact production `Content-Security-Policy` (`script-src 'self'`).
- [ ] **Step 2: Implement `src/models/events.rs` SEO queries, `Hooks::after_context` `SpaShellTemplate` caching in `src/app.rs`, and `src/controllers/seo.rs`.**
- [ ] **Step 3: Run `cargo test --test mod requests::seo` and `cargo test transport`** and verify green.

### Task 3: `frontend/index.html` defaults, `vite.config.ts` proxy & `useDocumentTitle` hook

**Files:**
- Modify: `frontend/index.html`, `frontend/vite.config.ts`
- Create: `frontend/src/lib/useDocumentTitle.ts`, `frontend/src/lib/useDocumentTitle.test.tsx`

- [ ] **Step 1: Write failing Vitest unit tests in `frontend/src/lib/useDocumentTitle.test.tsx`:**
  - Formats `"Khám phá sự kiện — FCAJ Sharing"` and dynamic event titles, strips control characters, truncates >120-char titles with `…`, preserves initial server-injected `<title>` while `pageTitle === null` on cold load, and overwrites stale prior-route titles immediately on client-side SPA transitions.
  - Verifies `frontend/index.html` contains `<!-- fcaj-seo:start -->`, `<!-- fcaj-seo:end -->`, `<meta name="description">`, `og:title`, `og:description`, and `twitter:card`, with zero inline `<script>` or inline `style`.
- [ ] **Step 2: Update `frontend/index.html` and `frontend/vite.config.ts`, and implement `frontend/src/lib/useDocumentTitle.ts`.**
- [ ] **Step 3: Run `npm.cmd --prefix frontend test -- useDocumentTitle`** and verify green.

### Task 4: Wire `useDocumentTitle` across all 25 page components & full verification gates

**Files:**
- Modify: all 25 page files under `frontend/src/pages/{public,auth,me,admin}/**` and `frontend/src/pages/NotFoundPage.tsx`
- Create: `frontend/src/App.titles.test.tsx`

- [ ] **Step 1: Write failing route-title Vitest integration tests in `frontend/src/App.titles.test.tsx`:**
  - Navigates across public (`/events`, `/events?view=calendar`, `/events/:eventId`, `/unsubscribe`), auth (`/login`, `/register`, `/verify-email`, `/forgot-password`, `/reset-password`, `/account-suspended`), member (`/me`, `/settings/notifications`, `/me/email-ownership`, `/me/participations`, `/me/participations?tab=submissions`, `/me/participations/:id/ticket`, `/me/submissions/:id`, `/events/:id/apply`), admin (`/admin/events`, `/admin/events/new`, `/admin/events/:id`, `/admin/events/:id/edit`, `/admin/check-in`, `/admin/registrations`, `/admin/registrations/:id`, `/admin/waitlist`, `/admin/review`, `/admin/submissions/:id`, `/admin/users`, `/admin/users/:id`, `/admin/notifications`, `/admin/settings`), and `*` (`NotFoundPage`), asserting exact Vietnamese `document.title` values and asserting that `?token=secret` or user email addresses never appear in `document.title`.
- [ ] **Step 2: Wire `useDocumentTitle` into all 25 page components per §4.3.**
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

1. **Unified brand suffix (`"— FCAJ Sharing"`):** Replaces `<title>FCAJ DN</title>` with `<title>FCAJ Sharing — Cộng đồng chia sẻ kỹ thuật</title>` on the root shell and `"<Page / Event Title> — FCAJ Sharing"` across OpenGraph tags and all 28 SPA routes (`configurable` via `settings.seo`). Confirm `"FCAJ Sharing"` as the canonical site name?
2. **Draft privacy vs. public event indexing (`/events/{event_id}` & `/sitemap.xml`):** Enriches `<head>` and lists in `/sitemap.xml` **only** public non-draft events (`published`, `completed`, `cancelled`), while `draft` UUIDs return the exact unmodified default `index.html` (`200 OK`, `Cache-Control: no-cache`) indistinguishable from unknown UUIDs so crawlers learn zero draft metadata while Admins can still open `/events/<draft_uuid>` in the SPA. Confirm?
3. **`robots.txt` banner image allowance (`Allow: /api/v1/events/*/banner/` above `Disallow: /api/`):** Keeps all `/api/*`, `/admin/`, `/me/`, and token-bearing auth routes disallowed while allowing RFC 9309-compliant social/search crawlers (Google, Twitter/X, LinkedIn) to fetch public Wave 2 event cover banners referenced by `og:image` and `JSON-LD` `image`. Confirm?
