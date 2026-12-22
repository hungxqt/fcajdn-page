---
name: "AWS First Cloud AI Journey"
description: "Monochrome, token-driven UI for the FCAJ event, ticket and check-in platform, derived from awsfcaj.com."
version: "alpha"

colors:
  surface:
    base: "#ffffff"
    muted: "#f5f5f5"
    hover: "#ebebeb"
    inverse: "#000000"
  text:
    strong: "#0a0a0a"
    default: "#171717"
    muted: "#525252"
    subtle: "#737373"
    inverse: "#ffffff"
  border:
    hairline: "#e5e5e5"
    default: "#d4d4d4"
    focus: "#000000"
  action:
    primary: "#171717"
    primary-hover: "#0a0a0a"
    secondary: "#f5f5f5"
    secondary-hover: "#e5e5e5"
  status:
    error-ring: "#fb2c36"
    error-text: "#c10007"
    error-hover: "#9f0712"
    error-surface: "#fef2f2"
    # Seat availability only (owner request); never decorative.
    success-text: "#008236"
    success-surface: "#f0fdf4"
    success-border: "#b9f8cf"
    warning-text: "#a65f00"
    warning-surface: "#fffbeb"
    warning-border: "#fee685"
    # Status pills: success=approved, warning=pending, info=waitlisted/changes requested, error=rejected/revoked/event canceled, done=completed, neutral=canceled/withdrawn/expired. Always with an icon.
    info-text: "#1447e6"
    info-surface: "#eff6ff"
    done-text: "#314158"
    done-surface: "#f1f5f9"
    # Event format tags (upcoming events only); past events use the neutral tag and text-past.
    format-in-person-text: "#1447e6"
    format-in-person-surface: "#eff6ff"
    format-online-text: "#7008e7"
    format-online-surface: "#f5f3ff"
    format-hybrid-text: "#00786f"
    format-hybrid-surface: "#f0fdfa"
    text-past: "#737373"
  honor:
    # Leaderboard ranks 1-3 only: avatar ring, rank numeral, honor mark (owner request, ADR-056); never decorative.
    gold: "#8A6300"
    silver: "#5F6670"
    bronze: "#8F4F1F"

typography:
  display:
    xl:
      fontFamily: "Geist, sans-serif"
      fontSize: "72px"
      fontWeight: 600
      lineHeight: "1.05"
      letterSpacing: "-0.05em"
    lg:
      fontFamily: "Geist, sans-serif"
      fontSize: "48px"
      fontWeight: 600
      lineHeight: "1.1"
      letterSpacing: "-0.05em"
  heading:
    md:
      fontFamily: "Geist, sans-serif"
      fontSize: "20px"
      fontWeight: 600
      lineHeight: "1.4"
      letterSpacing: "-0.01em"
  body:
    md:
      fontFamily: "Geist, sans-serif"
      fontSize: "16px"
      fontWeight: 400
      lineHeight: "1.75"
    sm:
      fontFamily: "Geist, sans-serif"
      fontSize: "14px"
      fontWeight: 400
      lineHeight: "1.5"
  label:
    md:
      fontFamily: "Geist, sans-serif"
      fontSize: "14px"
      fontWeight: 500
      lineHeight: "1.4"

rounded:
  xs: "2px"
  sm: "4px"
  md: "6px"
  lg: "9999px"

spacing:
  "1": "6px"
  "2": "8px"
  "3": "10px"
  "4": "12px"
  "5": "14px"
  "6": "20px"
  "7": "24px"
  "8": "40px"

components:
  button-primary:
    backgroundColor: "{colors.action.primary}"
    textColor: "{colors.text.inverse}"
    typography: "{typography.label.md}"
    rounded: "{rounded.lg}"
    padding: "{spacing.2} {spacing.7}"
  button-secondary:
    backgroundColor: "{colors.action.secondary}"
    textColor: "{colors.text.default}"
    typography: "{typography.label.md}"
    rounded: "{rounded.lg}"
    padding: "{spacing.2} {spacing.7}"
  card:
    backgroundColor: "{colors.surface.base}"
    textColor: "{colors.text.default}"
    rounded: "{rounded.md}"
    padding: "{spacing.7}"
  input:
    backgroundColor: "{colors.surface.base}"
    textColor: "{colors.text.strong}"
    typography: "{typography.body.sm}"
    rounded: "{rounded.md}"
    padding: "{spacing.2} {spacing.4}"
  alert-error:
    backgroundColor: "{colors.status.error-surface}"
    textColor: "{colors.status.error-text}"
    typography: "{typography.body.sm}"
    rounded: "{rounded.md}"
    padding: "{spacing.4}"
---

# AWS First Cloud AI Journey: Design System

Source of truth for every UI built in `frontend/`. Read this file first, then `tokens.json` (machine values) and `theme.css` / `variables.css` (CSS output). Do not invent values that are not listed here.

**Provenance.** Extracted from <https://awsfcaj.com/> (the original DESIGN capture, Geist + neutral oklch palette). It replaces the earlier `docs/UI_DESIGN` set (18px/24px radii, "clinical blueprint"). Values marked **extension** were not in the capture; they exist so real screens can be built without one-off values and are the only additions allowed.

**Surface.** The capture inferred "e-commerce storefront". That is wrong for this product. The real surface is an event platform: public event pages, registration, tickets, check-in, feedback, and an admin console. Component rules below apply to those screens.

## Overview

Clean, functional, implementation-oriented. A near-achromatic interface: white and light-gray surfaces, near-black text, hairline borders, and Geist type. Actions are pill-shaped, containers are squarely soft (6px). Red is reserved for destructive and error states. There is no brand hue. Emphasis comes from weight, size and ink contrast, not color. Tone of copy: concise, confident, specific verbs ("Register for event", not "Submit").

## Colors

Source oklch values are converted to hex (checked with `ui color convert`). Use the semantic names in code, never raw hex.

| Token | Hex | Source | Use |
|---|---|---|---|
| `surface.base` | `#ffffff` | `color.surface.raised` | Cards, popovers, inputs, page body |
| `surface.muted` | `#f5f5f5` | oklch(0.97 0 0) | Page canvas, secondary button, subtle fills |
| `surface.hover` | `#ebebeb` | extension | Row/ghost hover on muted surfaces |
| `surface.inverse` | `#000000` | `color.surface.base` | Footer, inverse bands, focus ring |
| `text.strong` | `#0a0a0a` | oklch(0.145 0 0) | Headings, input text |
| `text.default` | `#171717` | oklch(0.205 0 0) | Body text, primary button fill |
| `text.muted` | `#525252` | extension | Secondary text, helper text, anything on `surface.muted` |
| `text.subtle` | `#737373` | oklch(0.556 0 0) | Placeholder, captions. **Only on `surface.base`** |
| `text.inverse` | `#ffffff` | | Text on `action.primary` / `surface.inverse` |
| `border.hairline` | `#e5e5e5` | extension | Dividers, card edges |
| `border.default` | `#d4d4d4` | oklch(0.87 0 0) | Input and outline-button borders (the capture's `shadow.1` inset ring) |
| `border.focus` | `#000000` | capture `shadow.3` | 2px focus ring |
| `status.error-ring` | `#fb2c36` | oklch(0.637 0.237 25.331) | Error ring/border, icons. Never as small text |
| `status.error-text` | `#c10007` | extension | Error text (6.4:1 on white) |
| `status.error-surface` | `#fef2f2` | extension | Error banner fill |
| `honor.gold` / `honor.silver` / `honor.bronze` | `#8A6300` / `#5F6670` / `#8F4F1F` | extension (ADR-056) | Community leaderboard ranks 1 / 2 / 3 only: avatar ring, rank numeral, honor mark. See "Community leaderboard exception" |

The capture named the grays "text.primary/secondary/tertiary" in an order that does not match their meaning (its "primary" is the lightest gray). Do not carry those names forward; use the table above.

Contrast rules (WCAG 2.2 AA, measured):
- `text.subtle` on `surface.base` is 4.74:1 (pass). On `surface.muted` it is 4.35:1 (fail). Use `text.muted` there (7.17:1).
- `status.error-ring` on white is 3.81:1: allowed for borders and icons (3:1), forbidden for text. Use `status.error-text`.
- `text.inverse` on `action.primary` is above 17:1.

## Themes: Light and Ink

Two themes share every component, token name and layout. Light is the palette above. Ink is a dark theme with its own surfaces, not an inversion: an ink-colored canvas, light text, a three-step surface hierarchy and subtle borders. The brand stays monochrome in both.

**Modes.** `System` (default) follows `prefers-color-scheme` live; `Light`; `Ink`. The choice is saved in this browser only (`localStorage` key `fcaj:theme`, values `system|light|ink`) and synced to other tabs. It is never sent to the server. The "Ink theme" switch on `/admin/settings` (runtime switch `ink_theme_enabled`, any admin, audited; ADR-056) turns Ink and every theme control off; the page then renders Light on its next full load and the stored choice is kept. `INK_THEME_ENABLED` (default on, `settings.theme.ink_theme_enabled`) is only the switch's initial value.

**How it is applied.** `GET /theme-init.js`, a same-origin classic script in `<head>`, sets `<html data-theme="light|ink">`, `data-ink-theme="enabled|disabled"`, `<meta name="color-scheme">` and `<meta name="theme-color">` (`#ffffff` / `#111315`) before the first paint, so there is no flash of the wrong theme. Each theme sets `color-scheme`, so scrollbars, form controls and date pickers match. Ink overrides the Layer 1 variables on `:root[data-theme='ink']`; every Tailwind utility reads them, so components never branch on the theme. `light-dark()` is not used: the build target (Chrome 107, Safari 16, Firefox 104) predates it.

**Ink tokens** (values in `tokens.json` under `$extensions["fcaj.theme"].ink`; contrast measured on the Ink surfaces):

| Token | Ink | Contrast |
|---|---|---|
| `surface.base` (cards, inputs, popovers) | `#111315` | |
| `surface.muted` (page canvas) | `#1B1E21` | |
| `surface.hover` | `#25292E` | |
| `surface.inverse` | `#E8EAED` | tooltips, selected tabs, small emphasis |
| `text.strong` | `#F1F3F5` | 16.7:1 on base |
| `text.default` | `#E8EAED` | 15.5:1 on base, 13.9:1 on muted |
| `text.muted` | `#A0A6AD` | 7.6:1 on base, 6.8:1 on muted, 6.0:1 on hover |
| `text.subtle`, `status.text-past` | `#8B9198` | 5.85:1 on base, 5.26:1 on muted (unlike Light, allowed on muted) |
| `text.inverse` | `#111315` | 15.5:1 on `action.primary` |
| `border.hairline` / `border.default` | `#262A2F` / `#30363D` | 1.29:1 / 1.52:1, as subtle as Light |
| `border.focus`, `action.primary-hover` | `#FFFFFF` | |
| `action.primary` | `#E8EAED` | the primary pill is light with dark text |
| `action.secondary` / `-hover` | `#1B1E21` / `#25292E` | |
| `status.error-ring` / `-text` / `-surface` / `-border` | `#FF6467` / `#FF8F8F` / `#2A1416` / `#5A2428` | ring 6.45:1, text 7.9:1 on its surface |
| `status.success`, `warning`, `info`, `done`, `format-*` (text / surface / border) | see `tokens.json` | every text at least 8.5:1 on its surface |
| `chart.series-2` | `#2DD4BF` | 10.0:1 |
| `honor.gold` / `honor.silver` / `honor.bronze` | `#E2C46A` / `#C3C9D1` / `#D99A66` | 10.94 / 11.17 / 7.77:1 on base, at least 6.1:1 on hover |
| `glass.bg` / `bg-strong` / `fallback` | `rgba(17,19,21,.80)` / `rgba(27,30,33,.92)` / `rgba(17,19,21,.96)` | |
| `glass.border` / `glass.scrim` | `rgba(255,255,255,.08)` / `rgba(0,0,0,.60)` | |
| `shadow.ring` / `ring-error` | `inset 0 0 0 1px #30363D` / `#FF6467` | |
| `shadow.focus` | `0 0 0 2px #111315, 0 0 0 4px #FFFFFF` | the canvas gap keeps the ring visible around light pills |
| `shadow.card` | `0 0 0 1px #262A2F, 0 1px 2px rgba(0,0,0,.5)` | |
| `shadow.overlay` | `0 0 0 1px rgba(255,255,255,.06), 0 16px 40px rgba(0,0,0,.6)` | |

Theme-independent (no Ink value): `glass.dark-*` (they sit over photos and video), `shadow.focus-inverse`, `paper.qr-foreground` `#000000` and `paper.qr-background` `#ffffff`. Every new color token needs an Ink value or a reason to be theme-independent. Placeholders without their own color use `text.subtle` in Ink.

**Paper and stage scopes.** Two classes pin the Light palette inside a subtree whatever the theme; the scope root sets its own background and text color.
- `.theme-paper`: documents and scannable codes. QR frames (ticket, enlarged ticket QR, TOTP setup, certificate, event feedback QR card), the certificate sheet, badge previews and the email-preview demo QR. QR codes always draw `#000000` on `#ffffff` with a white quiet zone. Downloaded ticket images, share-card PNGs, the feedback QR SVG and badge exports read `PAPER` and `QR` from `palette.generated.ts`, never the screen colors.
- `.theme-stage`: surfaces that are dark by design and stay identical in both themes. The presenter and kiosk frame, the lucky-draw, live-poll and feedback-QR presenters, the check-in camera viewport, the featured-meeting media column, the hero video, the dark home bands (What we do, FAQ) and `CfpBand`, which gains a 1px `glass.dark-border` edge in Ink.

**Print.** Print always uses Light: a generated `@media print` block resets the Ink variables, and the logo is not inverted in print.

**Theme switch: ink spread.** A user's choice (quick toggle, menu, selector) starts `document.startViewTransition()`. The new theme is revealed through a soft, uneven ink blot that grows from the click point (the control's center for keyboard activation) across the whole viewport, in both directions.
- Mask: CSS radial gradients on `::view-transition-new(root)`, one core (solid to 0.9 of the radius, 50% at 0.95, transparent at 1.0) plus six feathered lobes. The radius grows with `cubic-bezier(0.2, 0.1, 0.8, 0.8)`; the lobes with `cubic-bezier(0.25, 0.08, 0.75, 0.88)`, so the edge starts round and turns uneven. Registered `@property` lengths are animated with Web Animations; no inline style is written and the CSP is unchanged.
- Duration 560ms. End radius: distance to the farthest corner / 0.9 + 24px. No cross-fade, no layout change, and `::view-transition` has `pointer-events: none`, so the page stays clickable. CSS color transitions are off for two frames during the swap.
- A new choice during a spread skips the running one; the last choice wins.
- Instant swap, no animation: no View Transition API or `@property` support, `prefers-reduced-motion: reduce`, a hidden page, or no change in the resolved theme. Never animated: first load, reload, back/forward restore, OS change in System mode, sync from another tab.

**Where the controls are.**
- Quick toggle: a 44px icon pill `Ink theme` (`aria-pressed`), first item of the header's right cluster, from 1024px up for every role. Below 1024px it is not rendered: the 768px guest header has 8px of free space and the 320px guest and staff headers have none. It flips the rendered theme. A flip to the OS's own scheme returns to `System` instead of pinning that scheme; a flip away from it is stored as `Light` or `Ink`. Whether the target matches the OS is checked only at the click: a stored choice that the OS later matches stays stored.
- Account menu (signed in, 768px and up): `Theme` radio group `System` / `Light` / `Ink`.
- Site menu sheet (below 768px, every role): the segmented selector `System` / `Light` / `Ink`.
- Account settings: tab `Appearance` at `/me/profile/appearance`.
- Guests between 768px and 1023px have no control and follow System. With the switch off, every control and the Appearance tab are hidden.

## Community leaderboard exception

The community leaderboard (`/leaderboard`) and the member contribution page (`/members/:id/contributions`) carry the only color and motion exceptions of this system (owner request, ADR-056). Everything else on those pages follows the monochrome rules.

**Honor colors.** `honor.gold`, `honor.silver` and `honor.bronze` (Light `#8A6300` / `#5F6670` / `#8F4F1F`, Ink `#E2C46A` / `#C3C9D1` / `#D99A66`). The color exception is "(owner request); never decorative": they appear only on the 2px avatar ring, the rank numeral and the small honor mark (lucide `Trophy` for rank 1, `Medal` for 2 and 3, `aria-hidden` plus visually hidden "Rank N") of ranks 1-3, on the podium and in the contribution page header. Ranks 4 and up use `text.strong`. Every value is at least 4.5:1 on `surface.base`, `surface.muted` and `surface.hover` in both themes (generator contrast test).

**Podium.** A grid in DOM rank order; from 768px the grid areas place the columns 2-1-3 with `align-items: end`, so the bottoms align. Card heights don't depend on the data: Top 2 and Top 3 have `min-block-size: 20.5rem` and Top 1 is 17.5% taller (ratio 1.15-1.20 checked by Playwright at 1024 and 1440 px). Below 768px Top 1 spans both columns above Top 2 and Top 3, with a 16rem minimum. Names wrap to two reserved lines and end with an ellipsis; `title` holds the full name.

**Motion exceptions.** Exactly three, all inside `@media (prefers-reduced-motion: no-preference)` only:
1. Podium entrance: cards fade in and rise 8px over `motion.instant` (150ms), staggered by `motion.stagger` (60ms), once per page mount.
2. Points counter: the three podium totals count up over `motion.counter` (600ms), once per mount; the final value is in the accessibility tree from the first render.
3. Page transition: a 150ms root cross-fade (View Transition API) between a board card or row and the contribution page; skipped during an ink spread and under reduced motion. Focus moves to the page's `<h1>`.

**Forbidden effects.** No glow, metallic gradients, shimmer, decorative shadows, glass, hover elevation or transforms, confetti, or other gaming effects. Hover changes only the background and border; focus uses `shadow.focus`.

## Typography

Family: Geist (self-host or load from the bundled font; fallback `ui-sans-serif, system-ui, -apple-system, "Segoe UI", Roboto, "Helvetica Neue", Arial, sans-serif`). Base: 16px / 400 / line-height 28px.

| Token | Size | Weight | Line height | Tracking | Origin |
|---|---|---|---|---|---|
| `display.xl` | 72px | 600 | 1.05 | -0.05em | capture `xl` (hero only, desktop) |
| `display.lg` | 48px | 600 | 1.1 | -0.05em | capture `lg` (page title) |
| `heading.md` | 20px | 600 | 1.4 | -0.01em | capture `md` |
| `body.md` | 16px | 400 | 28px | 0 | capture base |
| `body.sm` | 14px | 400 | 1.5 | 0 | capture `xs` |
| `label.md` | 14px | 500 | 1.4 | 0 | buttons, form labels, badges |

Extensions (use only when a screen needs them): 12px caption (`0.05em` uppercase tracking), 24px and 32px headings (`-0.025em`). Below 640px, `display.xl` drops to 48px and `display.lg` to 32px. Never set body text under 14px. Enable `font-feature-settings: "ss01", "cv11"` on Geist.

## Layout

- Spacing tokens (px): `1`=6, `2`=8, `3`=10, `4`=12, `5`=14, `6`=20, `7`=24, `8`=40. Extensions: 4, 16, 32, 48, 64 (section gaps and page padding only).
- Content max width 1280px (`/me` pages 960px), page padding 16px (mobile) / 24px (>=768px) / 32px (>=1024px). Section gap 40px desktop, 24px mobile (`layout.section-gap`, `layout.section-gap-mobile`). Supersedes the earlier 48-80px.
- Grid: 12 columns desktop (gutter 16px), 8 tablet (16px), 4 mobile (12px).
- Card padding `space.7` (24px) desktop, `space.6` (20px) mobile. Element gap 8-12px.
- Density: compact. Buttons are 36px high (32px in dense admin tables). Minimum touch target 44x44px on touch viewports; extend the hit area with padding if the visual is smaller.
- Breakpoints: 640, 768, 1024, 1280. Mobile-first; layouts must work at 375px with no horizontal scroll.

### Page patterns (chosen: "Schedule & Action-First")

Source: layout research for FCAJ (`Nghiên Cứu Bố Cục FCAJ.docx`, Phương án B). Routes keep their current paths (`/me/participations`, `/me/registrations`); do not rename them.

| Screen | Desktop (1280 container) | Mobile (375) |
|---|---|---|
| App shell | Sticky header 52px: logo left; links Sự kiện, Nộp bài Speaker, FAQ; right: Vé của tôi, avatar/auth. Skip link is the first focusable element | Header 48px (full logo + menu) and Bottom Nav 56px (Trang chủ, Sự kiện, Vé QR, Cá nhân). Bottom Nav is hidden on `/events/:id`, `/events/:id/apply` and `/admin/*` |
| Home | Compact community header (H1, one sentence, 3-4 KPI in Geist Mono), upcoming events feed, open-CFP strip, FAQ accordion, minimal footer | Same order in one column; `UpcomingTicketBanner` shown at top when the user has an approved ticket within 72h |
| Events list | Tabs (Sắp diễn ra / Mở CFP / Đã diễn ra), search, filters; **date-grouped list**: left 2 cols sticky date marker, right 10 cols `EventRowCard` | Tabs full width, search, horizontally scrolling filter chips, one column |
| Event detail | 2 columns: left 7 (badges, H1, summary, `AgendaList`, speakers, description, venue), right 5 sticky (`EventActionCard`: time, place, `CapacityMeter`, primary CTA, optional speaker CTA) | Decision-first order; `StickyRegisterBar` (68px) pinned bottom; `scroll-padding-bottom: 84px` |
| Apply (member) | One short form or drawer, auto-filled from profile, max 3 custom questions | Same, single column |
| Apply (speaker) | 3-step stepper: talk content, speaker profile, confirm; autosave draft; deadline in GMT+7 | Same, one step per screen |
| My account | One column, max 960px, 4 tabs; next ticket pinned first | Tabs scroll horizontally; QR 220x220 on solid white, ticket code in mono, "Lưu ảnh vé" within thumb reach |
| Admin | Sidebar 220px (system level) + per-event sub-nav (Tổng quan, Hàng chờ duyệt, Waitlist, Check-in, Submissions, Email); approvals as split workbench: table + sticky inspector panel (keyboard: A approve, W waitlist, R reject, J/K move) | Sidebar becomes drawer; approvals as cards with 3 actions, details in bottom sheet; "Quét QR" shortcut at top |

Rules (must):
- Primary action is one filled pill per view region. Member registration is always the default; speaker registration is a secondary outline pill shown only while CFP is open.
- Bulk approve / reject / email always passes through `OutboxConfirmDialog` (recipient count, filter, email template preview).
- Address and online-meeting links stay hidden (show district or "Online") until the registration is `approved`.
- Bottom Nav and `StickyRegisterBar` must never overlap: where `StickyRegisterBar` shows, Bottom Nav is hidden.
- Date and time use Geist Mono with `tabular-nums` and show the timezone (GMT+7) when it is not the user's.

### Logo

File: `frontend/public/brand/fcaj-danang-logo.svg` (AWS + First Cloud AI Journey Đà Nẵng, aspect about 4:1, black on transparent). Use `fill: currentColor`, never recolor to a brand hue. Header: height 32px desktop, height 28px mobile, clear space of 8px. Use the full lockup at every width; no compact mark exists.

In Ink the logo is inverted with a CSS filter on `[data-slot='brand-logo'] img` (white on the ink canvas; no second asset and no layout change), except in print. `public/favicon.svg` switches its fill to white under `prefers-color-scheme: dark` so the tab icon stays visible on dark browser chrome.

## Elevation & Depth

Flat. Depth comes from 1px rings, not blur. Shadows are neutral black, never tinted.

| Token | Value | Use |
|---|---|---|
| `shadow.ring` | `inset 0 0 0 1px #d4d4d4` | Inputs, outline buttons (capture `shadow.1`) |
| `shadow.ring-error` | `inset 0 0 0 1px #fb2c36` | Invalid inputs (capture `shadow.2`) |
| `shadow.focus` | `0 0 0 2px #000000` | Focus-visible ring on every interactive element (capture `shadow.3`). Add `outline-offset` or a white gap so it stays visible on dark fills |
| `shadow.card` | `0 0 0 1px #e5e5e5, 0 1px 2px rgba(0,0,0,.06)` | Cards (extension) |
| `shadow.overlay` | `0 12px 32px rgba(0,0,0,.12)` | Menus, popovers, dialogs (extension) |

### Glass (functional layers only)

Glass is a **functional** material: it exists only on layers that float above scrolling or underlying content, so the blur has something to show. It is not decoration. The page background stays flat white/gray, with no gradients and no color orbs.

| Layer | Fill | Blur | Edge |
|---|---|---|---|
| Header (sticky), Bottom nav, Sticky register bar | `glass.bg` (white 80%) | `blur.lg` 12px | 1px `glass.border` on the content-facing side |
| Popover, dropdown, select, tooltip, bulk action bar | `glass.bg-strong` (white 90%) | `blur.md` 8px | 1px `glass.border` + `shadow.overlay` |
| Dialog / sheet backdrop | `glass.scrim` (black 40%) | `blur.sm` 4px | none |
| Content panel over video | `glass.dark-bg` (black 62%) | `blur.lg` 12px | 1px `glass.dark-border` (white 12%) |

`.glass` is the light, subtle material for the header, sticky bars and popovers. `.glass-dark` is reserved for readable content panels placed directly over photo or video media; use `glass.dark-text` (white) and the solid near-black `glass.dark-fallback`. Do not use `.glass-dark` as a general card treatment.

Glass must not be used on: cards, event rows, tables, forms, inputs, buttons, badges, QR codes and tickets (QR needs a solid `#ffffff` quiet zone). Do not stack glass on glass.

Rules (must):
1. Text on glass must reach 4.5:1 against the **darkest** content that can scroll behind it. Do not rely on average luminance.
2. Provide a solid fallback: wrap in `@supports not (backdrop-filter: blur(1px))` and use `glass.fallback` (white 95%).
3. Under `prefers-reduced-transparency: reduce` remove the blur and use the matching solid fallback: `glass.fallback` for light glass and `glass.dark-fallback` for `.glass-dark`.
4. Focus rings (`shadow.focus`) must stay fully visible on glass; never clip them.
5. Keep blur at or below 12px; avoid animating `backdrop-filter`.

Tailwind mapping: `bg-white/80 backdrop-blur-lg border-black/5` (header, bars), `bg-white/90 backdrop-blur-md` (popovers).

Motion: `motion.duration.instant` = 150ms, `ease-out`, for hover/focus/pressed color and shadow changes. Respect `prefers-reduced-motion`: remove transforms, keep color changes instant.

## Shapes

| Token | Value | Applies to |
|---|---|---|
| `rounded.xs` | 2px | Checkbox, scrollbar thumb, inline code |
| `rounded.sm` | 4px | Tags, table-row highlights, tooltips |
| `rounded.md` | 6px | Cards, inputs, selects, menus, dialogs, alerts |
| `rounded.lg` | 9999px (pill) | Buttons, badges, avatars, toggles, segmented controls |

Do not use 18px or 24px radii from the retired design.

## Components

Every component must ship the states: default, hover, focus-visible, active, disabled, loading, error. Behaviour is specified for keyboard, pointer and touch. Use the tokens in the front-matter `components` block as the base.

| Component | Spec |
|---|---|
| Button, primary | Fill `action.primary`, text `text.inverse`, `label.md`, pill, 36px high, padding 8px 24px. Hover `action.primary-hover`. Active: same fill, no transform. Disabled: 50% opacity, `cursor:not-allowed`, no hover. Loading: keep width, replace label with spinner, `aria-busy="true"`, ignore clicks |
| Button, secondary | Fill `action.secondary`, text `text.default`, hover `action.secondary-hover` |
| Button, outline | Transparent, `shadow.ring`, hover fill `surface.muted` |
| Button, destructive | Outline style with `status.error-text` text; hover fill `status.error-surface`; confirm step required for irreversible actions |
| Input / select / textarea | White fill, `shadow.ring`, `rounded.md`, `body.sm`, placeholder `text.subtle`. Focus: `shadow.focus`. Error: `shadow.ring-error` plus a visible message in `status.error-text` linked with `aria-describedby`. Label always visible above the field |
| Card | `surface.base`, `shadow.card`, `rounded.md`, padding `space.7`. Clickable cards are one link/button with a single focus ring on the whole card |
| Badge | Pill, `label.md` at 12-14px, `surface.muted` fill, `text.default`. Status never conveyed by color alone: include text |
| Navigation | Header 52px (48px below 768px), `surface.base`, bottom hairline. Current page uses `aria-current="page"` and `text.strong` weight 600. Collapses to a menu button under 768px |
| Table / list | Hairline row dividers, 44px min row height, hover `surface.muted`. Long text truncates with ellipsis and exposes full text via `title` or expandable row; horizontal scroll inside the container, never the page |
| Alert | `status.error-surface` fill, `status.error-text` text, `rounded.md`, `role="alert"` for errors |
| Dialog | `surface.base`, `shadow.overlay`, `rounded.md`, focus trapped, `Esc` closes, focus returns to the trigger |

Edge cases every component must handle: long names (wrap or truncate, never overflow), empty state (one sentence plus one primary action), loading state (skeleton in `surface.muted`, no layout shift), and error state with a retry action.

### StatusBadge (fixed states)

Status is never conveyed by color alone: every state has text and an icon. Pill, `label.md`, 1px border.

| State | Label (vi) | Treatment |
|---|---|---|
| `approved` | Đã duyệt | Solid `action.primary` fill, `text.inverse`, check icon |
| `pending` | Chờ duyệt | `surface.base`, **dashed** `border.default`, clock icon |
| `waitlist` | Danh sách chờ | `surface.muted`, solid border, list icon |
| `checked_in` | Đã check-in | `surface.base`, solid `border.focus` (2px), check-circle icon |
| `past` | Đã diễn ra | `surface.muted`, `text.muted`, no border |
| `declined` / `canceled` | Từ chối / Đã hủy | `status.error-surface`, `status.error-text`, `status.error-ring` border, x icon |

### Standard components (names to reuse)

`TopNav`, `MobileBottomNav`, `SkipLink`, `CommunityHeaderBar`, `UpcomingTicketBanner`, `QuickFilterBar`, `DateGroupedEventList`, `EventRowCard`, `EventActionCard`, `CapacityMeter`, `AgendaList`, `SpeakerCard`, `StickyRegisterBar`, `StatusBadge`, `RegistrationDrawer`, `SpeakerWizardStepper`, `TicketCard`, `QRCodePanel`, `AdminSidebar`, `EventSubNav`, `ApprovalSplitWorkbench`, `DataTable`, `ApplicantInspectorPanel`, `BulkActionBar`, `QrScannerView`, `OutboxConfirmDialog`. Build them from shadcn/ui primitives in `frontend/src/components/ui/`; do not create a second component with the same purpose.

## Do's and Don'ts

**Do**
- Use semantic tokens (`--color-*`, `--space-*`, `--radius-*`); never raw hex or px in components.
- Show `shadow.focus` on every focusable element; support keyboard-only use.
- Use descriptive action labels ("Download ticket", "Check in attendee").
- Keep one primary button per view region.
- Test contrast whenever text sits on `surface.muted` or `surface.inverse`.

**Don't**
- Don't add a brand color, gradient or decorative shadow.
- Don't use glass on content surfaces (cards, tables, forms, QR) or add gradient orbs behind it.
- Don't use `status.error-ring` for text or as a decorative accent.
- Don't introduce new radii, spacing or font sizes; request a token instead.
- Don't use non-descriptive labels ("Click here", "Submit", "OK").
- Don't hide or remove focus outlines, and don't signal state by color only.

## Implementation Stack

- React 19, Vite, TypeScript, React Router. Styling with **Tailwind CSS (v4) + shadcn/ui on Radix UI**, icons `lucide-react`, tables `@tanstack/react-table`.
- Tokens are the single source. Colors and shadows (both themes) are generated from `tokens.json` by `npm run tokens` (in `frontend/`) into `src/styles/themes.generated.css`, `src/lib/theme/palette.generated.ts` and the generated regions of `src/styles/tailwind.css` (`@theme`) and `src/theme/theme-init.js`; the outputs are committed. `npm run tokens:check` fails when they are stale and runs as a test in `npm test`. Layout, spacing and type tokens are hand-maintained in `tokens.css` and `tailwind.css`. Components use token-backed utilities, never arbitrary values like `p-[13px]` or `text-[#333]`.
- shadcn components live in `frontend/src/components/ui/` and are edited to match this file (pill buttons, 6px cards, `shadow.focus` ring). One component per purpose; compose, do not fork.
- Legacy CSS (`global.css`, custom `.flex`/`.gap-3` utilities) is removed screen by screen. New code must not add to it.
- Fonts: `@fontsource/geist` (400/500/600) and Geist Mono for numerals and codes.

## Accessibility Acceptance (WCAG 2.2 AA)

Testable pass/fail checks for every screen:
1. Tab through the page: every interactive element receives a visible `shadow.focus` ring, in logical order, with no keyboard trap.
2. Text contrast >= 4.5:1 (>= 3:1 for large text and UI borders), measured against the real background.
3. Pointer targets >= 24x24px (WCAG 2.2 minimum) and >= 44x44px on touch.
4. Every input has a programmatically associated label; errors are announced (`role="alert"` or `aria-describedby`).
5. Layout works at 375, 768 and 1440px with no horizontal page scroll; content reflows at 200% zoom.
6. `prefers-reduced-motion` removes non-essential motion.

## QA Checklist

- [ ] Only tokens from this file are used (`ui token-coverage` >= 0.8, target 1.0).
- [ ] All seven states exist for each new interactive component.
- [ ] Contrast pairs verified (`ui ds a11y`).
- [ ] Empty, loading, error and long-content states built.
- [ ] Checked at 375 / 768 / 1440px in Light and Ink.
- [ ] `ui gate` passes on a rendered page.

## Authoring Workflow (for AI agents)

1. Restate the design intent in one sentence.
2. Choose tokens from this file; do not invent values.
3. Define anatomy, variants and the seven states.
4. Add accessibility acceptance criteria.
5. Verify with `ui gate <page.html> --tokens docs/UI_DESIGN/tokens.json` and `ui ds a11y`.

## Change log

- **2026-12-22:** Added the community leaderboard exception (ADR-056): `honor.*` tokens with Light and Ink values, limited to ranks 1-3; the podium layout; three motion exceptions with `motion.stagger` and `motion.counter`; the forbidden effects. The Ink theme is now the "Ink theme" runtime switch on `/admin/settings`; `INK_THEME_ENABLED` is only its initial value.
- **2026-12-18:** Added the Ink theme (section "Themes: Light and Ink"): System / Light / Ink modes, Ink token values, paper and stage scopes, Light-only print, the ink-spread switch, selector placement, the Ink logo rule, and the `npm run tokens` generator that replaces `ui tokens compile`.
- **2026-11-21:** Synced the binding screen resolutions: `UpcomingTicketBanner` uses 72h; the header is 52px desktop and 48px mobile; the full logo remains at 28px on mobile because no compact mark exists; `EventSubNav` omits Feedback because there is no route.

