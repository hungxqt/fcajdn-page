# Ui — Style Reference
> clinical blueprint on frosted paper

**Theme:** light

Source measurements are normalized; roles and recommendations are interpreted. Font summary lists are independent, not paired by position. HTML examples are reconstructions, not source components.

shadcn/ui is a monochromatic design-system workshop: pure white canvas, soft warm-gray surfaces, and large-radius cards floating on hairline borders. The interface is almost entirely achromatic — black text, white surfaces, gray secondary tones — with a single destructive red reserved for error states and nothing else. Typography leans on Geist's geometric neutrality with tight letter-spacing on display sizes, creating a quiet, code-adjacent feel that reads as developer infrastructure rather than consumer product.

## Tokens — Colors

| Name | Value | Token | Role |
|------|-------|-------|------|
| Canvas | `#f5f5f5` | `--color-canvas` | Page background, muted surface fills, secondary buttons |
| Paper | `#ffffff` | `--color-paper` | Card surfaces, popover backgrounds, primary button fills |
| Surface Alt | `#fafafa` | `--color-surface-alt` | Sidebar background, subtle card variant, input resting state |
| Ink | `#0a0a0a` | `--color-ink` | Primary text, headings, button labels, icon strokes |
| Ink Soft | `#171717` | `--color-ink-soft` | Filled button backgrounds, secondary text on light surfaces |
| Mid Gray | `#737373` | `--color-mid-gray` | Muted body text, placeholder text, helper labels, icon fills at rest |
| Hairline | `#e5e5e5` | `--color-hairline` | Borders, input outlines, card edges, badge outlines |
| Ember | `#e7000b` | `--color-ember` | Red decorative accent for icons, marks, and small graphic details. Use as a supporting accent, not as a status color |

## Tokens — Typography

### Geist — All interface text — body at 14px/400, headings ranging 24–48px/600, buttons at 13–14px/500. Geist's geometric letterforms and uniform stroke width create a developer-tool neutrality; weight 600 at 48px with -0.05em tracking produces tight, confident display headlines that feel engineered rather than editorial. · `--font-geist`
- **Substitute:** Inter
- **Weights:** 400, 500, 600
- **Sizes:** 12, 13, 14, 16, 18, 24, 30, 36, 48
- **Line height:** 1.10, 1.11, 1.20, 1.33, 1.43, 1.50, 1.56, 1.63, 2.00
- **Letter spacing:** -0.0500em at display (48px), -0.0250em at subheading (24–30px), 0.0500em at caption (12px uppercase). Tracking tightens aggressively at large sizes and loosens slightly at small uppercase labels.
- **OpenType features:** `"ss01" on, "cv11" on`
- **Role:** All interface text — body at 14px/400, headings ranging 24–48px/600, buttons at 13–14px/500. Geist's geometric letterforms and uniform stroke width create a developer-tool neutrality; weight 600 at 48px with -0.05em tracking produces tight, confident display headlines that feel engineered rather than editorial.

### Type Scale

| Role | Family | Weight | Size | Line Height | Letter Spacing | Token |
|------|--------|--------|------|-------------|----------------|-------|
| caption | — | — | 12px | 1.33 | 0.6px | `--text-caption` |
| body | — | — | 14px | 1.43 | — | `--text-body` |
| body-lg | — | — | 16px | 1.5 | — | `--text-body-lg` |
| subheading | — | — | 18px | 1.56 | — | `--text-subheading` |
| heading-sm | — | — | 24px | 1.33 | -0.6px | `--text-heading-sm` |
| heading | — | — | 30px | 1.2 | -0.75px | `--text-heading` |
| heading-lg | — | — | 36px | 1.11 | -0.9px | `--text-heading-lg` |
| display | — | — | 48px | 1.1 | -2.4px | `--text-display` |

## Tokens — Spacing & Shapes

**Base unit:** 4px

**Density:** compact

### Spacing Scale

| Name | Value | Token |
|------|-------|-------|
| 4 | 4px | `--spacing-4` |
| 8 | 8px | `--spacing-8` |
| 12 | 12px | `--spacing-12` |
| 16 | 16px | `--spacing-16` |
| 20 | 20px | `--spacing-20` |
| 24 | 24px | `--spacing-24` |
| 48 | 48px | `--spacing-48` |

### Border Radius

| Element | Value |
|---------|-------|
| cards | 24px |
| small | 6px |
| badges | 18px |
| inputs | 18px |
| nested | 10px |
| buttons | 18px |

### Shadows

| Name | Value | Token |
|------|-------|-------|
| subtle | `oklab(0.145 -0.00000143796 0.00000340492 / 0.05) 0px 0px ...` | `--shadow-subtle` |
| subtle-2 | `lab(2.75381 0 0) 0px 0px 0px 0px` | `--shadow-subtle-2` |

### Layout

- **Page max-width:** 1280px
- **Section gap:** 48-80px
- **Card padding:** 20px
- **Element gap:** 8px

## Components

### Primary Filled Button
**Role:** High-emphasis action (Submit, Save, Create)

Background #0a0a0a, text #fafafa, border none, radius 18px, padding 0px 12px (compact) or 8px 16px (comfortable), font 14px Geist weight 500. Height ≈ 36–40px. The dark-on-light inversion is the only chromatic interaction in the system; the fully rounded radius (18px on a ~36px height) produces perfect pill geometry.

### Secondary Ghost Button
**Role:** Low-emphasis action (Cancel, Back)

Background #f5f5f5, text #0a0a0a, no border, radius 18px, padding 0px 12px or 8px 16px, font 14px weight 500. Soft gray fill reads as a tonal sibling to the primary rather than a muted alternative — both buttons share shape and type, differing only in lightness.

### Outline Button
**Role:** Tertiary action with visible boundary

Background transparent, text #0a0a0a, border 1px solid #e5e5e5, radius 18px, padding 0px 12px or 8px 10px. The hairline border defines the shape without weight — preferred when the button sits inside a card or alongside filled controls.

### Card
**Role:** Content container for blocks, previews, dashboard panels

Background #ffffff, radius 24px, border 1px solid #e5e5e5, shadow oklab(0.145/.05) 0 0 0 1px + rgba(0,0,0,0.1) 0 1px 3px + rgba(0,0,0,0.1) 0 1px 2px -1px, padding 20px. The 1px hairline shadow stacks with a faint elevation layer — cards sit visually raised but remain flat and understated.

### Nested Card Header/Footer
**Role:** Header or footer strip inside a card

Asymmetric radius — top corners 24px on header, bottom corners 24px on footer. Padding 20px horizontal, transparent fill. Provides a subtle tonal band within card boundaries without introducing a new color.

### Input Field
**Role:** Text entry, search, form controls

Background #f5f5f5 (resting) or transparent (inline), text #0a0a0a, border none at rest with 1px #e5e5e5 on focus, radius 18px, padding 8px 10px, font 14px weight 400. The soft gray fill differentiates the input from the card surface beneath it; focus replaces the fill with a 1px ring.

### Badge — Solid
**Role:** Tag, status pill, counter

Background #171717, text #fafafa, radius 18px, padding 2px 8px, font 12px weight 500. Pill-shaped at 18px radius — the minimum height creates a capsule tag.

### Badge — Soft
**Role:** Neutral label, category tag

Background #f5f5f5, text #171717, radius 18px, padding 2px 8px, font 12px weight 500. Same capsule geometry as solid badge, tonal variant.

### Badge — Outline
**Role:** Subtle tag with no fill

Transparent background, text #0a0a0a, radius 18px, padding 2px 8px. The lightest-weight tag — used when the label is informational rather than categorical.

### Sidebar Surface
**Role:** Left navigation panel

Background #fafafa, full-height, contained width. Sits one tonal step off the canvas (#f5f5f5) so the navigation reads as a distinct layer without introducing a divider line.

### Breadcrumb Trail
**Role:** Hierarchical path indicator

Inline text with chevron separators, font 14px weight 400, color #737373 for separators and #0a0a0a for the current segment. No background, no borders — purely typographic hierarchy.

### Stat Block
**Role:** Large numeric metric display

Label in 12–14px uppercase #737373, value in 30–48px weight 600 #0a0a0a with tight tracking. Progress bar or comparison text in 14px #737373. The block relies on typographic scale alone — no card chrome — to establish the metric.

### Search Trigger
**Role:** Command palette / search input

Background #f5f5f5, text #737373, radius 18px, padding 8px 10px, with a keyboard shortcut indicator (e.g., ⌘K) right-aligned. Functions as both a button and an input affordance.

### Destructive Action
**Role:** Delete, remove, revoke — error-adjacent interactions

Text or icon in #e7000b against the monochromatic palette. The red is the only chromatic hue in the system and appears exclusively in destructive or error contexts — it never decorates.

## Do's and Don'ts

### Do
- Use #0a0a0a on #ffffff for filled buttons — the dark inversion is the only primary action treatment.
- Maintain 18px radius on all buttons, inputs, and badges for perfect pill geometry; use 24px radius only on cards.
- Set display headlines at 48px/600 with -0.0500em tracking — Geist's geometric weight at this size with aggressive tightening produces the engineered headline voice.
- Reserve #e7000b exclusively for destructive states; never use it for decoration, branding, or non-error emphasis.
- Stack card shadows as 1px hairline + 1px + 2px offset — the combined effect is a barely-perceptible elevation that reads as 'card' without drama.
- Use #f5f5f5 for secondary surfaces and inputs; use #fafafa for sidebar and subtle card variants — the three-tone surface stack (canvas → soft → paper) creates layering without borders.

### Don't
- Do not introduce chromatic brand colors beyond #e7000b — the monochromatic palette is the system.
- Do not use border-radius values other than 18px (interactive) or 24px (containers); avoid square corners on any element.
- Do not skip the 1px hairline border on cards — the shadow alone does not define the card edge in this system.
- Do not set body text below 14px or above #737373 lightness — the type scale is deliberately compact.
- Do not apply gradients, colored shadows, or accent fills — every surface is a solid tone.
- Do not use letter-spacing wider than 0.05em or tighter than -0.05em; tracking outside this range breaks the typographic system.
- Do not mix filled and outline buttons of the same size in a single row without visual rhythm — alternate ghost or secondary variants.

## Surfaces

| Level | Name | Value | Purpose |
|-------|------|-------|---------|
| 0 | Canvas | `#f5f5f5` | Page background, broadest layer |
| 1 | Sidebar | `#fafafa` | Navigation surface, one step lighter than canvas |
| 2 | Card | `#ffffff` | Primary content container, brightest surface |
| 3 | Input Fill | `#f5f5f5` | Resting input field, matches canvas tone for subtle differentiation |

## Elevation

- **Card:** `0 0 0 1px rgba(23,23,23,0.05), 0 1px 3px rgba(0,0,0,0.1), 0 1px 2px -1px rgba(0,0,0,0.1)`
- **Button (filled):** `none — relies on tonal contrast, not shadow`
- **Input (focus):** `1px solid #e5e5e5 ring, no offset shadow`

## Imagery

Minimal imagery — the system is almost entirely UI. No hero photography, no illustrations, no decorative graphics. Product showcases are rendered as component mockups (cards, inputs, buttons) in a grid, serving as both documentation and visual content. Icons are thin-stroke geometric marks (likely Lucide-derived) at 1.5–2px stroke weight in #0a0a0a or #737373, used sparingly as functional cues. The visual language IS the UI components themselves — the page functions as a living style guide where every visible element is a design token made visible.

## Agent Prompt Guide

**Quick Color Reference**
- Canvas/background: #f5f5f5
- Card/surface: #ffffff
- Primary text: #0a0a0a
- Muted text: #737373
- Border: #e5e5e5
- primary action: #171717 (filled action)
- Destructive: #e7000b

**Example Component Prompts**
1. Create a dashboard stat card: white (#ffffff) background, 24px radius, 1px solid #e5e5e5 border, shadow 0 0 0 1px rgba(23,23,23,0.05) + 0 1px 3px rgba(0,0,0,0.1) + 0 1px 2px -1px rgba(0,0,0,0.1), 20px padding. Label in 12px uppercase #737373, value in 36px Geist weight 600 #0a0a0a with -0.025em tracking.

2. Create a filled dark button: background #0a0a0a, text #fafafa, no border, 18px radius, padding 0px 12px, font 14px Geist weight 500. Height 36px. No shadow — tonal contrast only.

3. Create a ghost secondary button: background #f5f5f5, text #0a0a0a, no border, 18px radius, padding 0px 12px, font 14px weight 500. Same dimensions as the filled button for visual parity.

4. Create an input field: background #f5f5f5, text #0a0a0a, placeholder #737373, no border at rest, 18px radius, padding 8px 10px, font 14px weight 400. On focus: 1px solid #e5e5e5 ring with no offset.

5. Create a badge tag: background #171717, text #fafafa, 18px radius (full pill), padding 2px 8px, font 12px Geist weight 500.

## Design Philosophy

shadcn/ui is built on three principles visible in every token: (1) achromatic by default — color is absence, not expression; (2) radius defines hierarchy — 18px for interactive elements, 24px for containers, never anything in between; (3) elevation is whisper-quiet — the card shadow is barely perceptible, relying on 1px hairlines and tonal contrast rather than dramatic drop shadows. The system is designed to be copied, modified, and owned — every value is explicit, every token is simple, and nothing is locked behind abstraction.

## Similar Brands

- **Vercel** — Same monochromatic palette, same Geist/geometric sans pairing, same pill-shaped buttons with tight letter-spacing on display text
- **Linear** — Identical approach to monochromatic UI with single accent for destructive states, tight typographic tracking, and hairline-bordered cards
- **Radix UI** — Same developer-tool visual language — neutral surfaces, geometric type, and component-first documentation layout
- **Tailwind UI** — Matching restrained palette, identical border-radius scale (large radii on containers), and code-adjacent minimal chrome
- **Cal.com** — Same compact density, same pill-badge system, and the same achromatic-first approach with red reserved for errors

## Quick Start

### CSS Custom Properties

```css
:root {
  /* Colors */
  --color-canvas: #f5f5f5;
  --color-paper: #ffffff;
  --color-surface-alt: #fafafa;
  --color-ink: #0a0a0a;
  --color-ink-soft: #171717;
  --color-mid-gray: #737373;
  --color-hairline: #e5e5e5;
  --color-ember: #e7000b;

  /* Typography — Font Families */
  --font-geist: 'Geist', ui-sans-serif, system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;

  /* Typography — Scale */
  --text-caption: 12px;
  --leading-caption: 1.33;
  --tracking-caption: 0.6px;
  --text-body: 14px;
  --leading-body: 1.43;
  --text-body-lg: 16px;
  --leading-body-lg: 1.5;
  --text-subheading: 18px;
  --leading-subheading: 1.56;
  --text-heading-sm: 24px;
  --leading-heading-sm: 1.33;
  --tracking-heading-sm: -0.6px;
  --text-heading: 30px;
  --leading-heading: 1.2;
  --tracking-heading: -0.75px;
  --text-heading-lg: 36px;
  --leading-heading-lg: 1.11;
  --tracking-heading-lg: -0.9px;
  --text-display: 48px;
  --leading-display: 1.1;
  --tracking-display: -2.4px;

  /* Typography — Weights */
  --font-weight-regular: 400;
  --font-weight-medium: 500;
  --font-weight-semibold: 600;

  /* Spacing */
  --spacing-unit: 4px;
  --spacing-4: 4px;
  --spacing-8: 8px;
  --spacing-12: 12px;
  --spacing-16: 16px;
  --spacing-20: 20px;
  --spacing-24: 24px;
  --spacing-48: 48px;

  /* Layout */
  --page-max-width: 1280px;
  --section-gap: 48-80px;
  --card-padding: 20px;
  --element-gap: 8px;

  /* Border Radius */
  --radius-md: 6px;
  --radius-lg: 10px;
  --radius-xl: 14px;
  --radius-2xl: 18px;
  --radius-3xl: 24px;

  /* Named Radii */
  --radius-cards: 24px;
  --radius-small: 6px;
  --radius-badges: 18px;
  --radius-inputs: 18px;
  --radius-nested: 10px;
  --radius-buttons: 18px;

  /* Shadows */
  --shadow-subtle: oklab(0.145 -0.00000143796 0.00000340492 / 0.05) 0px 0px 0px 1px, rgba(0, 0, 0, 0.1) 0px 1px 3px 0px, rgba(0, 0, 0, 0.1) 0px 1px 2px -1px;
  --shadow-subtle-2: lab(2.75381 0 0) 0px 0px 0px 0px;

  /* Surfaces */
  --surface-canvas: #f5f5f5;
  --surface-sidebar: #fafafa;
  --surface-card: #ffffff;
  --surface-input-fill: #f5f5f5;
}
```

### Tailwind v4

```css
@theme {
  /* Colors */
  --color-canvas: #f5f5f5;
  --color-paper: #ffffff;
  --color-surface-alt: #fafafa;
  --color-ink: #0a0a0a;
  --color-ink-soft: #171717;
  --color-mid-gray: #737373;
  --color-hairline: #e5e5e5;
  --color-ember: #e7000b;

  /* Typography */
  --font-geist: 'Geist', ui-sans-serif, system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;

  /* Typography — Scale */
  --text-caption: 12px;
  --leading-caption: 1.33;
  --tracking-caption: 0.6px;
  --text-body: 14px;
  --leading-body: 1.43;
  --text-body-lg: 16px;
  --leading-body-lg: 1.5;
  --text-subheading: 18px;
  --leading-subheading: 1.56;
  --text-heading-sm: 24px;
  --leading-heading-sm: 1.33;
  --tracking-heading-sm: -0.6px;
  --text-heading: 30px;
  --leading-heading: 1.2;
  --tracking-heading: -0.75px;
  --text-heading-lg: 36px;
  --leading-heading-lg: 1.11;
  --tracking-heading-lg: -0.9px;
  --text-display: 48px;
  --leading-display: 1.1;
  --tracking-display: -2.4px;

  /* Spacing */
  --spacing-4: 4px;
  --spacing-8: 8px;
  --spacing-12: 12px;
  --spacing-16: 16px;
  --spacing-20: 20px;
  --spacing-24: 24px;
  --spacing-48: 48px;

  /* Border Radius */
  --radius-md: 6px;
  --radius-lg: 10px;
  --radius-xl: 14px;
  --radius-2xl: 18px;
  --radius-3xl: 24px;

  /* Shadows */
  --shadow-subtle: oklab(0.145 -0.00000143796 0.00000340492 / 0.05) 0px 0px 0px 1px, rgba(0, 0, 0, 0.1) 0px 1px 3px 0px, rgba(0, 0, 0, 0.1) 0px 1px 2px -1px;
  --shadow-subtle-2: lab(2.75381 0 0) 0px 0px 0px 0px;
}
```

## Feature Patterns — Event Tickets & Admin Check-in

All Ticket & Check-in screens inherit the monochromatic surface hierarchy (`--color-canvas` `#f5f5f5`, `--color-paper` `#ffffff`, `--color-surface-alt` `#fafafa`), `24px` card radii, `18px` pill control radii, and `--color-ember` (`#e7000b`) reserved strictly for invalid/error states. Layout and visual rules MUST be authored in dedicated stylesheet classes (`tickets.css`, `check-in.css`) with **zero inline layout styles**, preserving `style-src 'self'` under the production Content Security Policy.

### 1. Participant Ticket Entry Actions (`MyParticipationsPage` & `MySubmissionDetailPage`)

- **Trigger placement**:
  - `/me/participations` (`MyParticipationsPage`): render an outline/secondary pill action **`"Xem vé"`** (`18px` radius) on eligible `attendee` (`status === 'registered'`) and `speaker` (`status === 'approved'`) rows, as well as historical rows where a ticket was previously issued (so the owner can inspect disabled status or past check-in time).
  - `/me/submissions/:submissionId` (`MySubmissionDetailPage`): render **`"Xem vé"`** linking to `/me/participations/${submission.participation_id}/ticket` when approved/issued. Never pass `submission.id` into the ticket URL.
- **Unissued states**: `pending` and `waitlisted` applications without ticket issuance never display an admission QR trigger. Navigating directly to `/me/participations/:participationId/ticket` when `409 ticket_not_issued` is returned renders a calm informational card explaining that tickets are issued only after approval — never an empty QR box or infinite loading spinner.
- **On-demand loading**: Fetch `GET /api/v1/me/participations/:participationId/ticket` only when opening the ticket route; never fire per-row ticket requests in participation lists.

### 2. Participant Ticket View (`/me/participations/:participationId/ticket` — `MyTicketPage`, `EventTicket`)

- **Guard & session hygiene**: Protected by `RequireAuth`. Revalidate on window `focus` and `document.visibilityState === 'visible'`; abort in-flight fetches on unmount; clear loaded ticket state immediately when authentication changes or logs out; never store ticket payloads in `localStorage`, `sessionStorage`, or a service-worker cache.
- **Ticket Card (`EventTicket`)**:
  - White `--color-paper` (`#ffffff`) card (`24px` radius, `1px solid #e5e5e5`, `--shadow-subtle`, `20px` padding) centered within a mobile-friendly single column (`max-width: 480px`).
  - **Metadata block**: Event title (`--text-heading-sm` `24px`/600), event start/end formatted via shared `formatEventDateTime` (`vi-VN` / `Asia/Ho_Chi_Minh`, no raw IANA timezone label), check-in window (`check_in_opens_at` – `check_in_closes_at`), participant display name, and capsule Role Badge (`Người tham dự` or `Diễn giả`, `18px` pill).
  - **SVG QR Code (`<QRCodeSVG>`)**:
    - Rendered **only when `ticket.admission_status === 'eligible'`** (including upcoming events before the 2-hour check-in window opens).
    - High-contrast `#000000` / `#0a0a0a` modules on pure `#ffffff` paper, `size={240}` minimum (`240×240` CSS px on roomy viewports, scaling cleanly without clipping on narrow screens), error-correction `level="M"`, `marginSize={4}` (mandatory 4-module quiet zone), `title="Mã QR check-in"`, and **no decorative logo or overlay**.
  - **Readable Grouped Ticket ID & Copy Action**:
    - Rendered for **every issued ticket** (`eligible` or `ineligible`) as 5 groups of 4 uppercase hex characters (`7A2F-9C10-BD63-E084-52AC`), preserving leading zeroes and encoding the exact same canonical 20-char ID as `EH1:<ticket_id>`.
    - Paired with a **`"Sao chép mã vé"`** outline/secondary pill button (`min-height: 48px` on touch viewports) announcing copy confirmation via `role="status"`.
  - **Admission & Historical Check-in States**:
    - `admission_status === 'eligible'` & `checked_in_at === null`: solid/soft neutral status badge + check-in window note.
    - `checked_in_at !== null`: displays formatted check-in timestamp (`Đã check-in lúc ...`).
    - `admission_status === 'ineligible'`: **hides `<QRCodeSVG>`**, labels the ticket invalid with icon + localized `blocked_reason` (`participation_ineligible`, `participant_suspended`, `event_cancelled`, `event_completed`, `event_not_published`, `event_ended`) accented sparingly with `#e7000b`, while retaining the readable grouped ID and any historical `checked_in_at`.

### 3. Admin Check-in Screen (`/admin/check-in` — `AdminCheckInPage`, `QrScannerPanel`, `CheckInResult`)

- **Navigation & contextual entry**:
  - Top/sidebar admin navigation item **`"Check-in"`** → `/admin/check-in` (`RequireAdmin`).
  - `AdminEventDetailPage` (`/admin/events/:eventId`) exposes a **`"Check-in"`** action linking to `/admin/check-in?event_id=<uuid>` to preselect the event. Never place `ticket_id` or `qr_payload` in URL parameters.
- **Phone-first single-column flow**:
  - Vertical order on mobile (`375px`+ portrait, no forced landscape, no camera prerequisite):
    1. **Event Selector & Active Event Header** (searchable/paginated admin event chooser; prominently displays selected event title, formatted date/time, and `[starts_at - 2h, ends_at)` check-in window banner).
    2. **Camera Controls & Preview (`QrScannerPanel`)**.
    3. **Manual Ticket ID Form**.
    4. **Check-in Result Card (`CheckInResult`)**.
    5. **Attendance Summary & Recent Check-ins List**.
  - **Touch & input sizing**: All interactive controls (`"Bật camera"`, `"Tắt camera"`, `"Quét vé tiếp theo"`, `"Check-in"`, `"Làm mới"`, event selector, manual ID `<input>`, pagination buttons) MUST provide **`min-height: 48px`** touch targets, **`16px` (`--text-body-lg`)** control text (preventing mobile browser auto-zoom on input focus), `18px` pill geometry, and clear `:focus-visible` outlines.
- **Camera Scanner Panel (`QrScannerPanel`)**:
  - **Explicit consent & context**: Starts in `idle` state with nearby Vietnamese copy explaining that camera video is decoded locally on the device for QR check-in before the admin taps **`"Bật camera"`**. Never auto-request `getUserMedia` on mount.
  - **Video surface**: `<video playsInline muted>` inside a `24px`-radius card frame, preferring rear camera (`preferredCamera: 'environment'`), requesting **zero audio/microphone tracks**.
  - **Scanner state machine**: `idle → requesting → scanning → submitting → result`.
  - **Single-submission guard**: Upon decoding one bounded `EH1:` payload, synchronously engage an in-flight ref lock (shared with manual submit) and pause scanning immediately so consecutive video frames cannot trigger duplicate requests. Resume scanning **only** when the admin explicitly activates **`"Quét vé tiếp theo"`**.
  - **Deterministic cleanup**: Stop media tracks and call `scanner.destroy()` on `"Tắt camera"`, switching to manual mode, changing selected event, route departure, logout, unmount (guarded across async `import('qr-scanner')` and `scanner.start()` boundaries), and `document.visibilityState === 'hidden'` (backgrounding returns to an explicit resume control).
  - **Error resilience**: Permission denial, missing camera hardware, non-HTTPS origin, or worker load failure displays a concise inline recovery notice (no repeated permission prompts) while keeping the Manual Ticket ID form fully active. Empty-frame scan misses produce no UI noise; non-`EH1:` QR codes show **`"Mã QR không hợp lệ"`** without navigating or calling the network.
- **Manual Ticket ID Form**:
  - Standard SPA `<form>` (`Enter` submits) containing a visible `<label>`, a single text `<input>` (`maxLength={64}`, paste enabled, `autoCorrect="off"`, `autoCapitalize="characters"`, `spellCheck={false}`, `autoComplete="off"`, `16px` text, `>= 48px` height), and a primary filled **`"Check-in"`** button (`#0a0a0a` fill, `#fafafa` text, `>= 48px` height).
  - Field-level validation (`400 validation_failed` or malformed local input) binds error text via `aria-invalid="true"` and `aria-describedby`.
  - When the selected event is outside `[starts_at - 2h, ends_at)` or not `published`, mutation controls explain why check-in is unavailable while keeping attendance history viewable.
- **Result & Error Feedback (`CheckInResult`, `role="status"`)**:
  - Every state combines an icon + explicit Vietnamese heading + structured details (never relying on color alone):
    - **Success (`201`, `checked_in`)**: Heading **`"Check-in thành công"`**, solid badge, participant **name** (`--text-subheading` / 600) and **role badge** (`Người tham dự` / `Diễn giả`) for staff visual verification, grouped `ticket_id`, `checked_in_at`, and admin name.
    - **Duplicate (`200`, `already_checked_in`)**: Heading **`"Đã check-in"`**, neutral/outline warning badge (distinct from both new success and hard error), participant name & role, and the **original** `checked_in_at`, original `method` (`QR` / `Thủ công`), and original `checked_in_by` admin name.
    - **Rejected (`404` / `409`)**: Destructive `#e7000b` hairline/icon accent + clear explanation (`ticket_not_found`, `participation_ineligible`, `participant_suspended`, `check_in_unavailable` reason) with **zero** cross-event or other-user data disclosure.
    - **Timeout / Uncertain Network**: Message **`"Chưa xác nhận kết quả. Thử lại cùng mã vé."`** with a `>= 48px` retry action preserving the captured event and credential; never render optimistic attendance or queue writes offline.
- **Attendance Summary & History**:
  - Three compact Stat Blocks (`Tổng đã check-in`, `Người tham dự`, `Diễn giả`) from `summary` (`checked_in_total`, `checked_in_attendees`, `checked_in_speakers` across the whole event), role filter pills, visible **`"Làm mới"`** button (`>= 48px`), and paginated history cards/rows ordered `(checked_in_at DESC, id DESC)` without exposing participant email addresses.

