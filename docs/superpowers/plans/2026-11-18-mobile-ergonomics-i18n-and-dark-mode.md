# Mobile Ergonomics (`375px`), Bilingual `VI / EN` UI Toggle (`Q25`) & Monochromatic Dark Mode Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. Do not implement code, run migrations, install dependencies, commit, or deploy until the user reviews this plan and explicitly authorizes execution. Resolve available equivalents of the template's skill names when implementation is requested. Do not modify `docs/SYSTEM_DESIGN.md`, `install.ps1`, or any other plan during planning.

**Goal:** Eliminate horizontal overflow down to `320px–375px` across the global header and Admin consoles while collapsing mobile Admin navigation above the fold for event-day check-in, ship a 100% CSP-compliant zero-FOUC monochromatic dark mode (`system` | `light` | `dark`) honoring `docs/UI_DESIGN/DESIGN.md`, and add a zero-dependency compile-time-typed bilingual `VI / EN` UI toggle (`Q25`) that preserves `Asia/Ho_Chi_Minh` event wall-clock formatting (`Q67`).

**Architecture:** Pure frontend CSS, React 19 context, accessibility (`<dialog>`), and TypeScript dictionary architecture—**zero database migrations, zero backend Rust changes, and zero new API endpoints (`Assigned API IDs: None`)**:
1. **Mobile Header, Collapsible Admin Nav & Card-Stacked Tables (`AppShell.tsx` + `global.css` + Admin queues):** Replace the unwrapped `< 768px` header flex row (`406px > 375px`) with a compact brand + `44×44px` trigger bar opening a native top-layer `<dialog>` (`MobileNavDrawer`), collapse `< 900px` `.admin-sidebar` into a sticky `48px` current-section switcher bar + `<dialog>` (`AdminNavDrawer`) so `/admin/check-in` starts immediately above the fold, and generalize `.admin-users-table` into a reusable `.table-responsive-cards` utility (`data-label`) across Admin tables plus narrow-viewport card fixes on `AdminWaitlistPage`.
2. **CSP-Safe Zero-FOUC Monochromatic Dark Mode (`tokens.css` + `themeInit.ts` + `ThemeContext.tsx`):** Respect `config/production.yaml` line 53 (`script-src 'self'; style-src 'self'`) with **zero inline `<script>` in `frontend/index.html`** and **zero inline `<style>`/`style={{}}` attributes**. Pair pure CSS `@media (prefers-color-scheme: dark)` on `:root:not([data-theme="light"])` (zero-FOUC first paint before JS runs in `system` mode) with synchronous `document.documentElement.dataset.theme` initialization at line 1 of `frontend/src/main.tsx` before `createRoot` mounts for explicit `'light' | 'dark'` `localStorage` overrides.
3. **Zero-Dependency Typed Bilingual `VI / EN` UI Toggle (`Q25`, `frontend/src/i18n/*`):** Define `vi` as the canonical `as const` message tree and enforce `export const en: Messages` against `WidenMessages<typeof vi>` so `tsc -b` fails at compile time if any key is missing or mismatched. Sync `<html lang="vi|en">`, `Intl.DateTimeFormat(locale === 'en' ? 'en-GB' : 'vi-VN', { timeZone: DEFAULT_DISPLAY_TIME_ZONE })` (`Asia/Ho_Chi_Minh` invariant `Q67`), FullCalendar locale (`viLocale` vs `'en-gb'`), and structured backend `ApiError` / field-validation code translations (`frontend/src/lib/{format,errors,validation,tickets}.ts`).

**Tech Stack:** Existing React 19.3, TypeScript 5.9 (`strict: true`), Vite 8.3, React Router 7.18, FullCalendar 7.1.5 (`@fullcalendar/react`), Lucide React, Vitest 5.1 + Testing Library (`jsdom`). **Zero new npm packages and zero new Rust crates.**

**Spec:** Wave 3 **Finding 21** (Rank #7 / item 20 in Wave 3 architecture report), `docs/SYSTEM_DESIGN.md` (`Q25` at line 11539, `Q67` at line 11750, Playwright `406 > 375` header overflow note at line 11779), `docs/UI_DESIGN/DESIGN.md`, and `config/production.yaml` (line 53 CSP). **Assigned API IDs: None.** All contracts in this document are **Proposed / Pending review**.

---

## Global constraints

- Follow `AGENTS.md` (**"Use the batteries"** — zero new npm dependencies or i18n runtime libraries) and `docs/UI_DESIGN/DESIGN.md`.
- **Strict Production CSP (`config/production.yaml:53`):**
  - `Content-Security-Policy` enforces `script-src 'self'; style-src 'self';`.
  - **NEVER** add an inline `<script>` tag to `frontend/index.html` (would be blocked by `script-src 'self'` and trigger `securitypolicyviolation`).
  - **NEVER** inject `<style>` tags or write JSX `style={{ ... }}` attributes (`style-src 'self'` compliance, `docs/UI_DESIGN/DESIGN.md:452`). Replace existing inline `style={{ ... }}` in touched files (`AppShell.tsx`, `AdminEventsPage.tsx`, `AdminReviewQueuePage.tsx`, `AdminUsersPage.tsx`, `EventsDiscoveryPage.tsx`, `EventCard.tsx`, `LoginPage.tsx`) with semantic classes in `global.css`.
- **Strict Monochromatic Design Language (`docs/UI_DESIGN/DESIGN.md`):**
  - Preserve the purely achromatic surface stack (`R === G === B` across all neutral tokens: `#0a0a0a` canvas → `#111111` sidebar → `#141414` card surface → `#1c1c1c` input/subtle fill → `#262626` hairline/hover → `#fafafa` primary ink in dark mode), `24px` container radii (`--radius-card`), `18px` interactive pill radii (`--radius-interactive`), and Geist typography.
  - Reserve red (`#e7000b` button fill / `#ff6467` high-contrast dark-surface text & icon accent) **exclusively** for destructive/error states—never introduce blue, green, amber, or purple accents.
  - Every foreground/background text pair in both Light and Dark themes MUST satisfy **WCAG 2.1 AA contrast (`>= 4.5:1` normal text, `>= 3.0:1` large text & interactive focus/boundaries)**.
  - **Optical QR & Scanner Invariants:** Ticket `<QRCodeSVG>` (`EventTicket.tsx` / `tickets.css`) MUST retain dark `#000000` modules on a pure `#ffffff` quiet-zone frame in **both** Light and Dark modes so optical/camera scanners never fail on inverted QR polarity.
- **Mobile Viewport & Touch Ergonomics (`WCAG 1.4.10 Reflow` & `WCAG 2.5.5 / 2.5.8`):**
  - `document.documentElement.scrollWidth === document.documentElement.clientWidth` (`0px` horizontal overflow) at `320px`, `375px`, `768px`, `900px`, and `1440px`.
  - All mobile header, drawer, switcher, and modal close controls MUST provide **`>= 44×44px`** touch targets (`>= 48px` height preserved on `/admin/check-in`).
- **Vietnam Timezone Wall-Clock Invariant (`Q67`, `frontend/src/lib/format.ts:16`):**
  - Switching UI locale between `'vi'` and `'en'` MUST keep `timeZone: DEFAULT_DISPLAY_TIME_ZONE` (`'Asia/Ho_Chi_Minh'`), `24-hour` `hourCycle: 'h23'`, unambiguous `DD/MM/YYYY` day-first ordering (`'vi-VN'` / `'en-GB'`), and **zero** raw IANA timezone strings in read-only views. `toDatetimeLocalValue` and `toIsoUtcOrNull` MUST remain locale-independent ISO `YYYY-MM-DDTHH:mm` helpers.
- **User Content & Email Boundary (`Q25` / `A14`):**
  - Only SPA chrome, navigation, form labels/hints/validation, status badges, date/month headings, accessibility labels, and mapped API error codes toggle between `VI` and `EN`. User-authored database fields (`title`, `description`, `topic_title`, `speaker_bio`, `reason`, `review_note`) and backend Tera emails remain untouched.
- Future verification commands before completion: `npm.cmd --prefix frontend run lint`, `npm.cmd --prefix frontend test`, and `npm.cmd --prefix frontend run build` (`tsc -b && vite build`), plus `cargo test` if full-stack verification is requested.

---

## 1. Verified baseline and scope

Inspected on 2026-11-18. Recheck before implementation.

| Existing file | Verified current behavior & exact gap |
|---|---|
| `config/production.yaml` (line 53) | Enforces `script-src 'self'; style-src 'self';` — prohibits inline FOUC `<script>` in `index.html` and inline `style` attributes. |
| `frontend/index.html` (lines 1–12) & `frontend/src/main.tsx` (lines 1–19) | Hardcodes `<html lang="vi">` and mounts `<App />` directly without theme or locale bootstrap. |
| `frontend/src/components/layout/AppShell.tsx` (lines 37–180) & `frontend/src/styles/global.css` (lines 78–185, 785–823) | `.app-header-inner` renders `.brand-link` (`~108px`) + `.header-nav` (`~96px` guest / `~352px` Admin) + auth actions (`~184px` guest) on one unwrapped row with `32px` horizontal padding and `16px` gaps, overflowing `406px > 375px` for guests (`SYSTEM_DESIGN.md:11779`) and `> 600px` for signed-in Admins. Line 179 also has inline `style={{ minWidth: 0 }}`. Below `900px`, `.admin-sidebar` renders all 8 Admin `<NavLink>` items as a static multi-row block above `<main>` children, pushing `/admin/check-in` ~`260px+` down on phones. |
| `frontend/src/styles/global.css` (lines 824–882, 1069–1108, 1307–1315) | Mobile `data-label` card-stacking CSS only matches `.admin-users-table`. `.select-inline` (`min-width: 180px`), `.select-min-190`, `.select-min-200`, and `.participation-item-main` (`min-width: 240px`) lack narrow-screen `min-width: 0` overrides for `320px` viewports. |
| `frontend/src/pages/admin/{AdminEventsPage,AdminRegistrationsQueuePage,AdminReviewQueuePage,AdminNotificationsPage,AdminEventDetailPage}.tsx` | Render 5-to-7 column `<table className="table">` views inside `.table-wrap` without `data-label` attributes or mobile card stacking; `AdminEventsPage` and `AdminReviewQueuePage` also contain legacy inline `style={{ ... }}` props. |
| `frontend/src/pages/admin/AdminWaitlistPage.tsx` (lines 218–398) | Already renders items as `<Card compact>` rather than `<table>`, but uses `.participation-item-main` (`min-width: 240px`) and unwrapped `name · email` lines that can crowd/overflow `320px` screens. |
| `frontend/src/styles/tokens.css` (lines 1–66) | Defines light-only `:root` tokens; lacks `color-scheme`, dark token overrides, `--bg-header-glass`, `--backdrop-scrim`, `--btn-destructive-bg`/`--btn-destructive-text`, and dark-safe `--destructive` text contrast. |
| `frontend/src/styles/global.css` (lines 83, 306, 644) & `frontend/src/components/events/events-calendar.css` (lines 41, 227–228, 297, 318–336) | Hardcodes light colors: sticky header `rgba(255, 255, 255, 0.92)`, modal backdrop `rgba(10, 10, 10, 0.45)`, FullCalendar `--fc-monarch-faint: rgba(10, 10, 10, 0.03)`, `#262626`/`#ffffff` upcoming dot, `rgba(255, 255, 255, 0.88)` ongoing location text (which becomes white-on-white when `--btn-primary-bg` inverts to `#fafafa` in dark mode!), and `#ffe4e6` cancelled hover fill. |
| `frontend/src/components/tickets/{EventTicket.tsx,tickets.css}` | `<QRCodeSVG>` uses `#FFFFFF` / `#000000` inside `240×240px` `.ticket-qr-svg` (`min-width: 240px`, which slightly exceeds `320px` card inner width `214px` unless capped below `375px`). |
| `frontend/src/lib/{format,errors,validation,tickets}.ts` & `EventsCalendar.tsx` | Hardcode Vietnamese strings (`'vi-VN'`, `viLocale`, status labels, `WAITLIST_NOTICE`, `PROMOTION_NOTICE`, `ERROR_MESSAGES`, validation messages). In `errors.ts:376`, `extractFieldErrors` returns server Vietnamese `first.message` before checking `first.code`. |
| `frontend/src/components/ui/Modal.tsx` (lines 35, 44, 50) | Hardcodes `id="modal-title"` (duplicate ID risk) and Vietnamese `aria-label="Đóng hộp thoại"`. |

### Proposed product defaults (for user review)

1. **Default locale & persistence (`eventhub_locale` in `localStorage`):** Default to **`'vi'`** (preserving current `<html lang="vi">` behavior and existing Vitest expectations when `localStorage` is empty). User selection (`'vi' | 'en'`) persists in `localStorage` across sessions and logouts without modifying `sessionStorage` auth tokens (`SEC-01`).
2. **Default theme & persistence (`eventhub_theme` in `localStorage`):** Three-state preference **`'system' | 'light' | 'dark'`**, defaulting to **`'system'`** so evening venue staff whose phones run OS dark mode get dark UI automatically on first paint with zero JS FOUC.
3. **Date/time display in English mode (`'en-GB'` + `'Asia/Ho_Chi_Minh'`):** Keep `DD/MM/YYYY, HH:mm` (`24h`) in Vietnam time (`Asia/Ho_Chi_Minh`) for both `'vi'` and `'en'` (`Q67`), localizing surrounding prose (`"Checked in (19:15 10/11 · QR)"`, `"December 2026"`, FullCalendar weekday headers with Monday `firstDay={1}`).
4. **Assigned API IDs: None.** Zero backend or database changes; `users.preferred_locale` is intentionally deferred until Product requests bilingual transactional emails (`Q25` / `A14`).

---

## 2. Mobile ergonomics, responsive drawers & card-table architecture

### 2.1. Mobile Global Header & Native `<dialog>` `MobileNavDrawer` (`< 768px`)

- **Desktop (`>= 768px`):**
  - `.app-header-inner` (`max-width: var(--container-max)`):
    - Left cluster (`min-width: 0`): `.brand-link` + `.header-nav` (`Events`, `My Participations`, `Admin`).
    - Right cluster (`flex-shrink: 0`): `LocaleSwitcher` (`VI` | `EN` segmented pill), `ThemeToggle` (`System` / `Light` / `Dark` cycle or segmented pill with tooltip/aria-label), and Auth controls (`UserAvatar` + `.header-user-name` truncated cleanly at `max-width: 150px` + `Logout`, or `Sign in` / `Register`).
- **Mobile (`< 768px`, verified down to `320px`):**
  - Hide `.header-nav` and `.header-desktop-actions` (`display: none`).
  - Render `.header-mobile-actions` (`display: inline-flex; align-items: center; gap: var(--space-2)`):
    - If signed in: `/me` avatar link (`44×44px` pill hit area, `aria-label={user.name}`).
    - If guest: compact secondary `Link` to `/login` (`min-height: 44px; padding: 0 12px`).
    - Hamburger menu `<button type="button" className="btn btn-secondary icon-btn-44" aria-label={t('nav.openMenu')} aria-expanded={mobileNavOpen} aria-controls={mobileDialogId}>` (`44×44px` minimum touch target per WCAG 2.5.5).
  - **Width budget at `320px`:** `12px` left pad + `108px` `.brand-link` + `8px` gap + `76px` (`/login` or `44px` avatar) + `8px` gap + `44px` menu button + `12px` right pad = **`268px <= 320px`** (`52px` spare margin; **`0px` horizontal overflow** at both `320px` and `375px`).
- **Native `<dialog>` `MobileNavDrawer` (`frontend/src/components/layout/MobileNavDrawer.tsx`):**
  - Uses `<dialog ref={dialogRef} id={mobileDialogId} className="drawer-dialog drawer-dialog-right" aria-labelledby={titleId}>` opened via `dialogRef.current.showModal()` and closed via `dialogRef.current.close()`.
  - Contains:
    1. Header row with brand title + `44×44px` close `<button>` (`<X size={18} />`, `aria-label={t('common.closeMenu')}`).
    2. Primary navigation links (`Events`, `My Participations` when authenticated, `Admin` when `isAdmin`) with `min-height: 48px` pill rows.
    3. Preferences section: labeled `LocaleSwitcher` (`Tiếng Việt` / `English`) and 3-option `ThemeToggle` (`Hệ thống` / `Sáng` / `Tối`), each option `min-height: 44px`.
    4. Account footer: user profile card (`/me`) + `Logout` button (or `Sign in` + `Register` CTAs for guests), all `min-height: 44px`.
  - **Dismissal & lifecycle invariants:**
    - `Escape` key closes natively via `<dialog>` `cancel`/`close` events synced to React state.
    - Backdrop click (`event.target === dialogRef.current`, because `.drawer-panel` fills the inner box with padding `0` on `<dialog>`) calls `onClose()`.
    - Route transitions (`location.pathname` or `location.search` change) and viewport widening above `768px` (`matchMedia('(min-width: 768px)')`) automatically close the drawer.

### 2.2. Collapsible Mobile Admin Navigation (`<= 900px`)

- Centralize the 8 Admin navigation entries into a typed `ADMIN_NAV_ITEMS` descriptor array in `AppShell.tsx` (matching active sub-routes: `/admin/events*` → `events`, `/admin/check-in*` → `checkIn`, `/admin/registrations*` → `registrations`, `/admin/waitlist*` → `waitlist`, `/admin/review*` and `/admin/submissions/*` → `review`, `/admin/users*` → `users`, `/admin/notifications*` → `notifications`, `/admin/settings*` → `settings`).
- **Desktop (`> 900px`):** Keep `.admin-sidebar` (`240px` sticky left rail) unchanged visually, replacing `<div style={{ minWidth: 0 }}>` (`AppShell.tsx:179`) with `.admin-content-area { min-width: 0; }`.
- **Mobile & Tablet (`<= 900px`):**
  - Hide `.admin-sidebar` (`display: none`).
  - Render `.admin-mobile-bar` (`position: sticky; top: var(--header-height); z-index: 35; min-height: 48px`) directly above `.admin-content-area`, displaying:
    - Active section icon + breadcrumb text (`Quản trị · Check-in` / `Admin · Check-in`, `min-width: 0`, `text-overflow: ellipsis`).
    - `<button type="button" className="btn btn-secondary btn-touch-44" aria-haspopup="dialog" aria-expanded={adminNavOpen} aria-controls={adminDialogId}>` (`Đổi mục` / `Sections`).
  - Tapping opens `<dialog className="drawer-dialog drawer-dialog-sheet">` (`AdminNavDrawer`), rendering a bottom-sheet / slide-over list of all Admin sections with `min-height: 48px` pill links, `aria-current="page"` on the active route, `Escape` + backdrop dismiss, route-change auto-close, and `matchMedia('(min-width: 901px)')` auto-close.
  - **Impact on `/admin/check-in`:** Reclaims ~`240px–300px` of vertical phone space so `1. Sự kiện` and camera/manual check-in controls appear immediately at the top of the viewport.

### 2.3. Reusable `.table-responsive-cards` Utility & Narrow-Viewport Safeguards

- In `frontend/src/styles/global.css` (`@media (max-width: 768px)`):
  - Generalize `.admin-users-table` rules (`lines 824–882`) to `:is(.table-responsive-cards, .admin-users-table)` so existing `AdminUsersPage` selectors keep working seamlessly while any `<table className="table table-responsive-cards">` transforms into stacked `24px`-radius cards on `<= 768px`:
    - `.table-wrap:has(:is(.table-responsive-cards, .admin-users-table))` removes outer horizontal-scroll wrapper chrome.
    - `thead` hides visually (`display: none`); `tr` becomes a bordered surface card; `td` becomes a flex key/value row with `td::before { content: attr(data-label); }` (`td:first-child` renders full-width header block without redundant `::before` label).
    - Reset `.cell-max-260`, `.cell-max-280`, and `.cell-min-150` inside mobile card `td`s (`max-width: none; min-width: 0; overflow-wrap: anywhere;`) so long emails/SMTP errors wrap cleanly at `320px`.
  - Add narrow-screen width guards (`@media (max-width: 640px)`):
    - `.select-inline, .select-min-190, .select-min-200 { width: 100%; min-width: 0; }`
    - `.participation-item-main { min-width: 0; width: 100%; overflow-wrap: anywhere; }` (fixes `AdminWaitlistPage.tsx:321` and `MyParticipationsPage.tsx` on `320px–375px` screens).
  - In `frontend/src/components/tickets/tickets.css`: add `@media (max-width: 374px) { .ticket-qr-svg { width: 100%; max-width: 240px; height: auto; min-width: 0; min-height: 0; aspect-ratio: 1 / 1; } }` so `>= 375px` keeps the exact `240×240` CSS px QR code (`DESIGN.md:406`) while `320px` scales without clipping.
- Apply `table-responsive-cards` + localized `data-label={t(...)}` across:
  1. `AdminEventsPage.tsx` (6 columns)
  2. `AdminRegistrationsQueuePage.tsx` (6 columns)
  3. `AdminReviewQueuePage.tsx` (6 columns)
  4. `AdminNotificationsPage.tsx` (7 columns)
  5. `AdminEventDetailPage.tsx` (Attendee roster 7 columns + Speaker submissions 5 columns)
  6. `AdminUsersPage.tsx` (localize existing 6 `data-label` attributes)
  7. `AdminWaitlistPage.tsx` (responsive card layout & filter/batch form wrapping down to `320px`).

---

## 3. CSP-safe monochromatic dark mode architecture

### 3.1. Zero-FOUC Strategy Under `script-src 'self'; style-src 'self'`

1. **Pure CSS System Default (`tokens.css`):**
   - Vite emits `<link rel="stylesheet" href="/assets/index-....css">` in `<head>`, which blocks first paint until parsed.
   - `tokens.css` applies the Dark token block under **two** selectors:
     - `:root[data-theme='dark']` (explicit user choice `'dark'`), and
     - `@media (prefers-color-scheme: dark) { :root:not([data-theme='light']) { ... } }` (default `'system'` mode when OS prefers dark).
   - When `eventhub_theme` is unset or `'system'`, `data-theme` is absent on `<html>`, so the browser paints the exact OS theme on frame 1 **before any JavaScript executes**, with zero inline `<script>`.
2. **Synchronous First-Line Module Bootstrap (`frontend/src/lib/themeInit.ts` → line 1 of `frontend/src/main.tsx`):**
   - `themeInit.ts` reads `localStorage.getItem('eventhub_theme')` inside `try/catch`:
     - `'light'` → `document.documentElement.dataset.theme = 'light'`
     - `'dark'` → `document.documentElement.dataset.theme = 'dark'`
     - `'system'` or missing/invalid → `delete document.documentElement.dataset.theme`
   - Imported at **line 1 of `frontend/src/main.tsx`** (before React or `createRoot`), applying explicit `'light'`/`'dark'` overrides synchronously before React renders a single component.

### 3.2. Monochromatic Token Table & WCAG AA Contrast Audit (`frontend/src/styles/tokens.css`)

All neutral tokens strictly maintain `R === G === B` (`0` chroma), inverting `DESIGN.md`'s paper-and-ink hierarchy into obsidian-and-chalk while preserving `>= 4.5:1` WCAG AA text contrast on every surface:

| CSS Custom Property | Light (`:root`) | Dark (`[data-theme='dark']` / `prefers-color-scheme: dark`) | Role & Verified Dark Contrast |
|---|---|---|---|
| `color-scheme` | `light` | `dark` | Native scrollbars, `<select>`, `<input type="datetime-local">` |
| `--bg-canvas` | `#f5f5f5` | `#0a0a0a` | Level 0 page background |
| `--bg-sidebar` | `#fafafa` | `#111111` | Level 1 sidebar, table `<th>`, nested gate/session cards |
| `--bg-surface` | `#ffffff` | `#141414` | Level 2 cards, `<dialog>` drawers, modals, inputs |
| `--bg-subtle` | `#f5f5f5` | `#1c1c1c` | Level 3 secondary pills, tabs track, stat boxes |
| `--bg-hover` | `#ebebeb` | `#262626` | Interactive hover surface |
| `--bg-header-glass` | `rgba(255, 255, 255, 0.92)` | `rgba(10, 10, 10, 0.90)` | Sticky `.app-header` translucent blur surface |
| `--backdrop-scrim` | `rgba(10, 10, 10, 0.45)` | `rgba(0, 0, 0, 0.72)` | `.modal-backdrop` and `<dialog>::backdrop` |
| `--text-primary` | `#0a0a0a` | `#fafafa` | Primary text (`17.6:1` on `#141414`, `16.3:1` on `#1c1c1c`) |
| `--text-secondary` | `#171717` | `#e5e5e5` | Labels & secondary ink (`14.7:1` on `#141414`) |
| `--text-muted` | `#525252` | `#b5b5b5` | Muted body text (`9.0:1` on `#141414`, `7.4:1` on `#262626`) |
| `--text-subtle` | `#737373` | `#949494` | Captions & helper text (`6.1:1` on `#141414`, `4.96:1` on `#262626` — avoids `#737373`'s `3.88:1` AA failure on dark!) |
| `--text-placeholder` | `#a3a3a3` | `#737373` | Input placeholder text |
| `--text-inverse` | `#ffffff` | `#0a0a0a` | Text on inverted ink surfaces |
| `--border-hairline` | `#e5e5e5` | `#262626` | 1px card, input, and table hairlines |
| `--border-strong` | `#d4d4d4` | `#404040` | Outline button & emphasized card borders |
| `--border-focus` | `#0a0a0a` | `#fafafa` | `2px` `:focus-visible` outline (`17.6:1`) |
| `--btn-primary-bg` | `#171717` | `#fafafa` | Primary filled button (chalk inversion in dark mode) |
| `--btn-primary-bg-hover` | `#0a0a0a` | `#e5e5e5` | Primary button hover |
| `--btn-primary-text` | `#ffffff` | `#0a0a0a` | Primary button label (`18.9:1` on `#fafafa`) |
| `--btn-primary-subtext` | `rgba(255, 255, 255, 0.88)` | `rgba(10, 10, 10, 0.78)` | Secondary text inside `--btn-primary-bg` (fixes FullCalendar ongoing location `12.6:1`) |
| `--btn-secondary-bg` | `#f5f5f5` | `#1c1c1c` | Secondary ghost/tonal pill |
| `--btn-secondary-bg-hover` | `#e5e5e5` | `#262626` | Secondary pill hover |
| `--btn-secondary-text` | `#171717` | `#fafafa` | Secondary pill text (`16.3:1`) |
| `--btn-destructive-bg` | `#e7000b` | `#e7000b` | Filled destructive button (`DESIGN.md` ember) |
| `--btn-destructive-bg-hover` | `#c50009` | `#c50009` | Filled destructive button hover |
| `--btn-destructive-text` | `#ffffff` | `#ffffff` | Filled destructive text (`4.77:1` on `#e7000b` in both themes!) |
| `--destructive` | `#e7000b` | `#ff6467` | Destructive text/icon on surfaces (`#e7000b` is `3.86:1` on `#141414`; `#ff6467` achieves `6.07:1` AA on dark!) |
| `--destructive-emphasis` | `#c50009` | `#ff6467` | High-contrast destructive text on `--destructive-bg` (`>= 5.66:1` in both themes) |
| `--destructive-bg` | `#fff1f2` | `#260b0e` | Destructive alert/badge/calendar surface |
| `--destructive-bg-hover` | `#ffe4e6` | `#361014` | Destructive hover surface |
| `--destructive-border` | `#fecdd3` | `#5c1920` | Destructive hairline border |
| `--fc-faint-bg` | `rgba(10, 10, 10, 0.03)` | `rgba(250, 250, 250, 0.04)` | FullCalendar `--fc-monarch-faint` |
| `--shadow-card` | `0 1px 2px rgba(10, 10, 10, 0.04)` | `0 1px 2px rgba(0, 0, 0, 0.45)` | Whisper-quiet dark elevation |
| `--shadow-elevated` | `0 12px 32px rgba(10, 10, 10, 0.08)` | `0 12px 32px rgba(0, 0, 0, 0.65)` | Hover card & popover shadow |
| `--shadow-modal` | `0 24px 64px rgba(10, 10, 10, 0.16)` | `0 24px 64px rgba(0, 0, 0, 0.80)` | Modal & drawer shadow |

### 3.3. Hardcoded Color Audit & Replacements

| File | Current hardcoded value | Planned token replacement |
|---|---|---|
| `frontend/src/styles/global.css:83` | `background: rgba(255, 255, 255, 0.92);` | `background: var(--bg-header-glass);` |
| `frontend/src/styles/global.css:305-311` | `.btn-destructive` uses `--destructive` + `--text-inverse` | `background: var(--btn-destructive-bg); color: var(--btn-destructive-text);` (`:hover` → `--btn-destructive-bg-hover`) |
| `frontend/src/styles/global.css:644` | `background: rgba(10, 10, 10, 0.45);` | `background: var(--backdrop-scrim);` (shared with `.drawer-dialog::backdrop`) |
| `frontend/src/components/events/events-calendar.css:41` | `--fc-monarch-faint: rgba(10, 10, 10, 0.03);` | `--fc-monarch-faint: var(--fc-faint-bg);` |
| `frontend/src/components/events/events-calendar.css:226-229` | `--fc-event-color: #262626; --fc-event-contrast-color: #ffffff;` | `--fc-event-color: var(--text-secondary); --fc-event-contrast-color: var(--text-inverse);` |
| `frontend/src/components/events/events-calendar.css:297` | `color: rgba(255, 255, 255, 0.88);` | `color: var(--btn-primary-subtext);` |
| `frontend/src/components/events/events-calendar.css:317-336` | `--destructive-hover` text & `background: #ffe4e6;` hover | `color: var(--destructive-emphasis); border-color: var(--destructive-border);` + `background: var(--destructive-bg-hover);` |
| `tickets.css:111`, `EventTicket.tsx:116-117` | `#ffffff` / `#000000` QR quiet zone & modules | **Preserved intentionally** (`--qr-paper: #ffffff`) for optical QR scanner reliability |
| `check-in.css:362, 384` | `#0a0a0a` camera box & `rgba(255,255,255,0.85)` guide reticle | **Preserved intentionally** over live `<video>` camera feed |

### 3.4. `ThemeContext` & Three-State `ThemeToggle`

- `frontend/src/context/ThemeContext.tsx` exposes:
  ```ts
  export type ThemePreference = 'system' | 'light' | 'dark';
  export type ResolvedTheme = 'light' | 'dark';
  export interface ThemeContextValue {
    theme: ThemePreference;
    resolvedTheme: ResolvedTheme;
    setTheme: (next: ThemePreference) => void;
  }
  ```
- Persists `theme` under `localStorage['eventhub_theme']` (`try/catch`), updates `document.documentElement.dataset.theme` via `applyThemeToDom(theme)`, and subscribes to `window.matchMedia('(prefers-color-scheme: dark)')` when `theme === 'system'` so `resolvedTheme` stays reactive.
- `ThemeToggle` (`frontend/src/components/layout/ThemeToggle.tsx`):
  - Renders a compact `role="group"` segmented pill (`Monitor` / `Sun` / `Moon` icons from `lucide-react`, `aria-pressed={theme === opt}`) in drawers and a compact header control on desktop with localized `aria-label` and visible text inside `MobileNavDrawer` (`Hệ thống` / `Sáng` / `Tối` | `System` / `Light` / `Dark`).

---

## 4. Zero-dependency typed bilingual `VI / EN` UI toggle (`Q25`)

### 4.1. Compile-Time Type-Checked Dictionary Architecture

- **`frontend/src/i18n/vi.ts`:** Canonical Vietnamese message tree (`export const vi = { common: {...}, nav: {...}, theme: {...}, auth: {...}, events: {...}, calendar: {...}, participations: {...}, submissions: {...}, tickets: {...}, feedback: {...}, account: {...}, admin: {...}, format: {...}, validation: {...}, errors: {...} } as const;`).
- **`frontend/src/i18n/types.ts`:**
  ```ts
  export type Locale = 'vi' | 'en';

  export type WidenMessages<T> = {
    readonly [K in keyof T]: T[K] extends string ? string : WidenMessages<T[K]>;
  };

  export type Messages = WidenMessages<typeof import('./vi').vi>;

  export type LeafPaths<T, Prefix extends string = ''> = {
    [K in keyof T & string]: T[K] extends string
      ? `${Prefix}${K}`
      : LeafPaths<T[K], `${Prefix}${K}.`>;
  }[keyof T & string];

  export type MessageKey = LeafPaths<Messages>;
  ```
- **`frontend/src/i18n/en.ts`:** `export const en: Messages = { ... };` — **compile-time guaranteed parity**: `tsc -b` (`npm run build`) fails immediately if any key is missing, misspelled, or extra in either `vi.ts` or `en.ts`, or if any component calls `t('invalid.key')`.
- **Interpolation:** `translate(messages, key, params)` replaces `{name}` tokens safely as plain strings without regex injection or `dangerouslySetInnerHTML`.

### 4.2. Synchronous `<html lang>` Bootstrap & `I18nContext`

- **`frontend/src/i18n/localeStore.ts`** (imported at line 2 of `frontend/src/main.tsx`):
  - Reads `localStorage.getItem('eventhub_locale')` (`'vi' | 'en'`, defaulting to `'vi'`), sets `document.documentElement.lang = locale`, and maintains module-level `getCurrentLocale()` / `setCurrentLocale(locale)` so non-React utility callers (`format.ts`, `errors.ts`, `validation.ts`, `tickets.ts`) always read the active locale synchronously during render!
- **`frontend/src/i18n/I18nContext.tsx`:**
  - Provides `{ locale, setLocale, t, messages } = useI18n()`.
  - `setLocale(next)` synchronously calls `setCurrentLocale(next)` (persisting `localStorage['eventhub_locale']` and updating `document.documentElement.lang = next`) and updates React state so every mounted page, date formatter, status badge, and error helper re-renders together in one pass.
- **`LocaleSwitcher.tsx`:** Accessible segmented pill (`VI` / `EN` with `lang="vi"` / `lang="en"` and localized `aria-label` + `aria-pressed`), placed in desktop `.app-header-inner` and `MobileNavDrawer`.

### 4.3. `Asia/Ho_Chi_Minh` Date/Time & FullCalendar Localization (`format.ts` & `EventsCalendar.tsx`)

- In `frontend/src/lib/format.ts`:
  - Pre-instantiate two `Intl.DateTimeFormat` instances (`'vi-VN'` and `'en-GB'`), **both** locked to `{ timeZone: DEFAULT_DISPLAY_TIME_ZONE, year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit', hourCycle: 'h23' }` (`DEFAULT_DISPLAY_TIME_ZONE = 'Asia/Ho_Chi_Minh'`).
  - Add `formatMonthHeading(month: string, locale = getCurrentLocale())` (`'Tháng 12, 2026'` vs `'December 2026'`).
  - Add optional `locale: Locale = getCurrentLocale()` parameter to all human-readable label helpers (`formatCheckInMethodLabel`, `formatCheckInRosterStatus`, `formatLocationLabel`, `locationTypeLabel`, `eventStatusLabel`, `submissionStatusLabel`, `registrationStatusLabel`, `speakerApplicationStatusLabel`, `fallbackStatusLabel`, `fallbackOutcomeLabel`, `approveBlockedReasonLabel`, `emailNotificationTypeLabel`, plus `getWaitlistNotice(locale)` / `getPromotionNotice(locale)` while retaining `WAITLIST_NOTICE` / `PROMOTION_NOTICE` exports for backward compatibility).
  - Keep `toDatetimeLocalValue` and `toIsoUtcOrNull` strictly locale-invariant (`'en-CA'` ISO `YYYY-MM-DDTHH:mm`).
- In `frontend/src/components/events/EventsCalendar.tsx`:
  - Pass `locale={locale === 'en' ? 'en-gb' : viLocale}` (`firstDay={1}` preserved) and localize `PHASE_LABELS`, `moreLinkText`, `moreLinkHint`, `closeHint`, `eventsHint`, and toolbar controls.

### 4.4. Localized Backend Error & Validation Code Mapping (`errors.ts`, `validation.ts`, `tickets.ts`)

- In `frontend/src/lib/errors.ts`:
  - Move all error codes (`invalid_credentials`..`http_504`), fallback validation codes (`required`, `length`, `email`, `url`, `https_required`, `range`, `out_of_range`, `contains_nul`, `single_line`), contextual `(code, reason)` branches (`getContextualErrorMessage`), and `CHECK_IN_UNCERTAIN_RETRY_MESSAGE` into `vi.ts` / `en.ts` (`errors.*`).
  - Update `getFriendlyErrorMessage(err, locale = getCurrentLocale())`, `getCheckInErrorMessage(err, locale = getCurrentLocale())`, and `extractFieldErrors(err, locale = getCurrentLocale())`:
    - Resolve known `first.code` / contextual `(err.code, reason)` / `err.code` through `messages.errors` **before** falling back to raw server `first.message` / `err.description` when `locale === 'en'` (in `'vi'`, preserve specific server validation `first.message` when present, keeping 100% existing test parity!).
    - Fall back to server `err.description` only when `err.code` is unmapped.
- Localize `validation.ts` (`validateEmail`, `validatePassword`, `validateName`, `parseTagsInput`, `validateSlideFile`, `validateRegistrationReason`, `validateReviewNote`) and `tickets.ts` (`participationRoleLabel`, `ticketBlockedReasonLabel`) using `locale = getCurrentLocale()`.

### 4.5. Scoped Route Coverage Matrix

| Scope Group | Covered Components & Pages |
|---|---|
| **1. Shell, Dialogs & Primitives** | `AppShell`, `MobileNavDrawer`, `AdminNavDrawer`, `LocaleSwitcher`, `ThemeToggle`, `Guards`, `Modal` (`useId()` + localized close `aria-label`), `Pagination`, `Feedback` (`LoadingState`), `NotFoundPage` |
| **2. Auth & Recovery** | `LoginPage`, `RegisterPage`, `VerifyEmailPage`, `ForgotPasswordPage`, `ResetPasswordPage`, `AccountSuspendedPage` |
| **3. Public Discovery, Calendar & Event Detail** | `EventsDiscoveryPage`, `EventCard`, `EventsCalendar`, `EventDetailPage`, `ProgramTab`, `ParticipationModal`, `RegistrationApplicationModal`, `UnsubscribePage` |
| **4. Participant `/me/*`, Tickets, Feedback & Account** | `MyParticipationsPage`, `MyTicketPage`, `EventTicket`, `MySubmissionDetailPage`, `ApplyToSpeakPage`, `SubmissionForm`, `SlideUploader`, `AccountPage`, `AvatarEditor`, `EmailOwnershipSection`, `EmailOwnershipConfirmPage`, `EventFeedbackPanel`, `StarRatingInput`, `SpeakerFeedbackSummaryCard` |
| **5. Admin Consoles** | `AdminCheckInPage` (`QrScannerPanel`, `CheckInResult`), `AdminEventsPage`, `AdminEventDetailPage` (`AdminEventFeedbackTab`), `AdminEventFormPage`, `AdminRegistrationsQueuePage`, `AdminRegistrationDetailPage`, `AdminWaitlistPage`, `AdminReviewQueuePage`, `AdminSubmissionDetailPage`, `AdminUsersPage`, `AdminUserDetailPage`, `ApplicantAttendanceBadge`, `AdminNotificationsPage`, `AdminSettingsPage` |

---

## 5. File and interface map

| File | Planned change |
|---|---|
| `frontend/src/lib/themeInit.ts` (new) | CSP-safe synchronous `dataset.theme` bootstrap + `applyThemeToDom` / `readStoredTheme` helpers. |
| `frontend/src/context/ThemeContext.tsx` (new) | `ThemeProvider` & `useTheme()` (`'system' | 'light' | 'dark'`, `resolvedTheme`, `matchMedia` listener, `localStorage` persistence). |
| `frontend/src/i18n/{types,vi,en,localeStore,I18nContext}.tsx` (new) | Zero-dependency compile-time-typed `VI / EN` dictionaries, `localeStore` `<html lang>` sync, `I18nProvider`, and `useI18n()` hook. |
| `frontend/src/components/layout/{ThemeToggle,LocaleSwitcher,MobileNavDrawer,AdminNavDrawer}.tsx` (new) | Accessible `44×44px` theme/locale pill switchers and native `<dialog>` mobile header & Admin section drawers. |
| `frontend/src/main.tsx` & `frontend/src/App.tsx` | Import `./lib/themeInit` and `./i18n/localeStore` at top of `main.tsx`; wrap `<App />` in `<I18nProvider>` + `<ThemeProvider>`. (`frontend/index.html` stays 100% free of inline scripts/styles.) |
| `frontend/src/styles/tokens.css` | Add semantic glass/scrim/destructive/FullCalendar tokens + `:root[data-theme='dark']` and `@media (prefers-color-scheme: dark) { :root:not([data-theme='light']) }` monochromatic dark palette (`color-scheme: light/dark`). |
| `frontend/src/styles/global.css`, `events-calendar.css`, `tickets.css` | Replace hardcoded colors with semantic tokens; add `< 768px` header, `< 900px` `.admin-mobile-bar`, `.drawer-dialog`, `.table-responsive-cards`, narrow `< 640px` / `< 375px` overflow guards, and CSP-safe layout utility classes (`.search-field-wrap`, `.admin-content-area`, etc.). |
| `frontend/src/components/layout/AppShell.tsx` & `frontend/src/components/ui/{Modal,Pagination,Feedback}.tsx` | Responsive header + `MobileNavDrawer` + `AdminNavDrawer` + `LocaleSwitcher` + `ThemeToggle`, remove inline `style`, `useId()` in `Modal`. |
| `frontend/src/lib/{format,errors,validation,tickets}.ts` | Locale-aware `vi-VN` / `en-GB` (`Asia/Ho_Chi_Minh`) formatting, localized status/notice helpers, and `VI / EN` `ApiError` / field-validation mapping. |
| `frontend/src/pages/{public,auth,me,admin}/*` & `frontend/src/components/{events,tickets,check-in,feedback,account,submissions,admin}/*` | Wire `useI18n()`, apply `.table-responsive-cards` + `data-label` across Admin tables, fix `AdminWaitlistPage` narrow-card wrapping, and remove remaining inline `style={{ ... }}` attributes on touched files. |
| `frontend/src/test/setup.ts` & new Vitest suites (`ThemeAndDarkMode.test.tsx`, `I18nToggle.test.tsx`, `MobileNavigationAndTables.test.tsx`) | Add `jsdom` `HTMLDialogElement` (`showModal`/`close`) & `matchMedia` shims where absent, plus unit/component tests for zero-FOUC theme init, contrast/token invariants, `VI / EN` parity, `Asia/Ho_Chi_Minh` formatting, and mobile/admin `<dialog>` drawers + responsive tables. |

---

## 6. Implementation tasks

### Task 1: CSP-Safe Monochromatic Dark Mode (`tokens.css`, `themeInit.ts`, `ThemeContext`, CSS color audit)

**Files:**
- Create: `frontend/src/lib/themeInit.ts`, `frontend/src/context/ThemeContext.tsx`, `frontend/src/components/layout/ThemeToggle.tsx`, `frontend/src/context/ThemeAndDarkMode.test.tsx`
- Modify: `frontend/src/main.tsx`, `frontend/src/App.tsx`, `frontend/src/styles/tokens.css`, `frontend/src/styles/global.css`, `frontend/src/components/events/events-calendar.css`, `frontend/src/components/tickets/tickets.css`

- [ ] **Step 1: Write failing Vitest tests (`ThemeAndDarkMode.test.tsx`)** verifying:
  - `themeInit` leaves `document.documentElement.dataset.theme` unset when `localStorage['eventhub_theme']` is absent or `'system'`, sets `'dark'` / `'light'` synchronously when stored, and handles throwing `localStorage` without crashing.
  - `ThemeProvider` + `ThemeToggle` switches across `'system' → 'light' → 'dark'`, persists `eventhub_theme`, reacts to `matchMedia('(prefers-color-scheme: dark)')` change events in `'system'` mode, and never touches `sessionStorage` auth keys.
  - Static CSS audit test reading `frontend/index.html`, `tokens.css`, `global.css`, and `events-calendar.css` asserts: zero inline `<script>`/`<style>` in `index.html`, `:root:not([data-theme='light'])` present under `@media (prefers-color-scheme: dark)`, zero raw `rgba(255, 255, 255, ...)` or `#ffe4e6` left in `global.css` / `events-calendar.css`, `#FFFFFF`/`#000000` preserved on `EventTicket` `<QRCodeSVG>`, and WCAG relative-luminance contrast `>= 4.5:1` across all Light and Dark text/surface token pairs in `tokens.css`.
- [ ] **Step 2: Implement `tokens.css`, hardcoded CSS replacements, `themeInit.ts` (line 1 of `main.tsx`), `ThemeContext.tsx`, and `ThemeToggle.tsx`.**
- [ ] **Step 3: Run `npm.cmd --prefix frontend test -- ThemeAndDarkMode` and `npm.cmd --prefix frontend run build`** and verify green.

### Task 2: Typed Bilingual `VI / EN` Core (`i18n/*`, `format.ts`, `errors.ts`, `validation.ts`, `tickets.ts`)

**Files:**
- Create: `frontend/src/i18n/types.ts`, `frontend/src/i18n/vi.ts`, `frontend/src/i18n/en.ts`, `frontend/src/i18n/localeStore.ts`, `frontend/src/i18n/I18nContext.tsx`, `frontend/src/components/layout/LocaleSwitcher.tsx`, `frontend/src/i18n/I18nToggle.test.tsx`
- Modify: `frontend/src/main.tsx`, `frontend/src/App.tsx`, `frontend/src/lib/format.ts`, `frontend/src/lib/errors.ts`, `frontend/src/lib/validation.ts`, `frontend/src/lib/tickets.ts`

- [ ] **Step 1: Write failing Vitest tests (`I18nToggle.test.tsx`)** covering:
  - Recursive key-set equality and `{placeholder}` token parity between `vi` and `en` dictionaries (every leaf string non-empty; identical `{param}` placeholder sets on every key!).
  - `localeStore` + `I18nProvider` default to `'vi'` (`<html lang="vi">`), toggle to `'en'` (`<html lang="en">`, `localStorage['eventhub_locale'] === 'en'`), and survive logout without resetting.
  - `formatEventDateTime`, `formatDateRange`, `formatSessionTimeSlot`, and `formatCheckInRosterStatus` render identical `Asia/Ho_Chi_Minh` wall-clock `DD/MM/YYYY, HH:mm` instants across `'vi'` and `'en'` (with localized English prose on `formatCheckInRosterStatus`, `formatMonthHeading`, `eventStatusLabel`, `registrationStatusLabel`, `fallbackOutcomeLabel`), while `toDatetimeLocalValue` and `toIsoUtcOrNull` stay 100% unchanged.
  - `getFriendlyErrorMessage` and `extractFieldErrors` return English messages for known `ApiError` codes, contextual `(code, reason)` pairs, and field validation codes (`required`, `length`, `out_of_range`) even when the mock backend payload carries Vietnamese `description` / `first.message`, falling back to `err.description` only for unknown codes.
- [ ] **Step 2: Implement `i18n/{types,vi,en,localeStore,I18nContext}`, `LocaleSwitcher`, and locale-aware `format.ts`, `errors.ts`, `validation.ts`, and `tickets.ts`.**
- [ ] **Step 3: Run `npm.cmd --prefix frontend test` and `npm.cmd --prefix frontend run build` (`tsc -b`)** and verify all existing + new tests pass with zero TypeScript errors.

### Task 3: `320px–375px` Mobile Header Drawer, `< 900px` Admin Nav Drawer & `.table-responsive-cards`

**Files:**
- Create: `frontend/src/components/layout/MobileNavDrawer.tsx`, `frontend/src/components/layout/AdminNavDrawer.tsx`, `frontend/src/components/layout/MobileNavigationAndTables.test.tsx`
- Modify: `frontend/src/test/setup.ts`, `frontend/src/styles/global.css`, `frontend/src/components/layout/AppShell.tsx`, `frontend/src/components/ui/Modal.tsx`, `frontend/src/pages/admin/{AdminEventsPage,AdminRegistrationsQueuePage,AdminReviewQueuePage,AdminWaitlistPage,AdminNotificationsPage,AdminEventDetailPage,AdminUsersPage}.tsx`

- [ ] **Step 1: Add `HTMLDialogElement` `showModal`/`close` test shim in `frontend/src/test/setup.ts` and write failing Vitest tests (`MobileNavigationAndTables.test.tsx`)** verifying:
  - `AppShell` renders the mobile menu `<button>` (`aria-expanded`), opens `MobileNavDrawer` via `showModal()`, exposes navigation links + `LocaleSwitcher` + `ThemeToggle` + auth actions, closes on `Escape` (`cancel` event), backdrop click, and route navigation, and has zero inline `style` attributes.
  - On `/admin/check-in`, `AppShell` renders `.admin-mobile-bar` displaying the current section (`Check-in`) and opens `AdminNavDrawer` to switch Admin routes without rendering an expanded 8-row list inline above `<main>` content.
  - `AdminEventsPage`, `AdminRegistrationsQueuePage`, `AdminReviewQueuePage`, `AdminNotificationsPage`, and `AdminEventDetailPage` render `<table className="table table-responsive-cards">` where every `<tbody>` `<td>` carries a non-empty `data-label` matching its `<thead>` `<th>` in both `'vi'` and `'en'`, and `AdminWaitlistPage` renders responsive cards without inline style violations.
- [ ] **Step 2: Implement `MobileNavDrawer`, `AdminNavDrawer`, `AppShell` responsive layout, `Modal` `useId()` + touch sizing, `.table-responsive-cards` CSS + narrow-screen guards in `global.css`, and Admin table `data-label` + inline-style cleanup.**
- [ ] **Step 3: Run `npm.cmd --prefix frontend test`, `npm.cmd --prefix frontend run lint`, and `npm.cmd --prefix frontend run build`** and verify green.

### Task 4: Full Bilingual `VI / EN` Page Wiring Across Public, Auth, `/me/*`, and Admin Views

**Files:**
- Modify:
  - Shared/Auth/Public: `frontend/src/components/layout/Guards.tsx`, `frontend/src/components/ui/{Pagination,Feedback}.tsx`, `frontend/src/pages/NotFoundPage.tsx`, `frontend/src/pages/auth/{LoginPage,RegisterPage,VerifyEmailPage,ForgotPasswordPage,ResetPasswordPage,AccountSuspendedPage}.tsx`, `frontend/src/pages/public/{EventsDiscoveryPage,EventDetailPage,UnsubscribePage}.tsx`, `frontend/src/components/events/{EventCard,EventsCalendar,ProgramTab,ParticipationModal,RegistrationApplicationModal}.tsx`
  - `/me/*` & Feedback/Tickets: `frontend/src/pages/me/{AccountPage,ApplyToSpeakPage,EmailOwnershipConfirmPage,MyParticipationsPage,MySubmissionDetailPage,MyTicketPage}.tsx`, `frontend/src/components/{account/AvatarEditor,account/EmailOwnershipSection,submissions/SubmissionForm,submissions/SlideUploader,tickets/EventTicket,feedback/StarRatingInput,feedback/EventFeedbackPanel,feedback/SpeakerFeedbackSummaryCard}.tsx`
  - Admin Consoles: `frontend/src/pages/admin/{AdminCheckInPage,AdminEventsPage,AdminEventDetailPage,AdminEventFormPage,AdminRegistrationsQueuePage,AdminRegistrationDetailPage,AdminWaitlistPage,AdminReviewQueuePage,AdminSubmissionDetailPage,AdminUsersPage,AdminUserDetailPage,AdminNotificationsPage,AdminSettingsPage}.tsx`, `frontend/src/components/{check-in/QrScannerPanel,check-in/CheckInResult,feedback/AdminEventFeedbackTab,admin/ApplicantAttendanceBadge}.tsx`

- [ ] **Step 1: Expand `I18nToggle.test.tsx`** with integration renders across representative routes (`EventsDiscoveryPage` + `EventsCalendar`, `LoginPage`, `EventDetailPage`, `MyParticipationsPage` + `EventTicket`, `AccountPage`, `AdminCheckInPage`, `AdminEventsPage`, `AdminRegistrationsQueuePage`, `AdminNotificationsPage`) asserting live UI switching from `'vi'` to `'en'` and back to `'vi'` without unmounting state, while keeping default `'vi'` renders 100% compatible with all existing frontend tests.
- [ ] **Step 2: Wire `useI18n()` across Public, Auth, `/me/*`, and Admin components**, removing remaining legacy inline `style={{ ... }}` attributes on touched JSX elements in favor of `global.css` classes.
- [ ] **Step 3: Run full verification gates:**
  - `npm.cmd --prefix frontend run lint`
  - `npm.cmd --prefix frontend test`
  - `npm.cmd --prefix frontend run build` (`tsc -b && vite build`)

---

## 7. Completion criteria & review questions for user

Before authorizing implementation, please confirm if these details look right:

1. **Zero backend / schema changes (`Assigned API IDs: None`):** Theme (`'system' | 'light' | 'dark'`) and UI language (`'vi' | 'en'`) persist locally in `localStorage` (`eventhub_theme`, `eventhub_locale`), while user-generated event/talk content and backend-rendered Tera emails stay in their authored language (`Q25` / `A14`). Keep `users.preferred_locale` out of scope until bilingual emails are requested?
2. **Default theme = `'system'` & default locale = `'vi'`:** Visitors whose OS prefers dark mode get zero-FOUC monochromatic dark mode automatically via CSS `@media (prefers-color-scheme: dark)` (`#0a0a0a` canvas / `#141414` cards / `#fafafa` chalk ink / `#e7000b` & `#ff6467` destructive-only red), while `<html lang="vi">` remains the default language until switched to `EN`. Confirm?
3. **Consistent `Asia/Ho_Chi_Minh` `DD/MM/YYYY, HH:mm` wall-clock timestamps in both `VI` and `EN` (`Q67`):** Both locales format event times in Vietnam time (`24h`, day-first `'vi-VN'` / `'en-GB'`) without raw IANA zone labels. Confirm?
