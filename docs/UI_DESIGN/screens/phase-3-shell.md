# Phase 3 — App shell and navigation

**Concept.** A compact, monochrome navigation shell keeps the current task reachable while Schedule & Action-First content receives the page width. Decisions #1–#8 apply; this phase specifically implements decision **#8** (full FCAJ lockup, 32px desktop / 28px mobile). Source: `DESIGN.md`, `tokens.json`, `decisions.md`.

## Shared shell contract
- **Purpose:** replace the wrapping legacy header that causes 375px horizontal overflow (radius finding D1), preserve every existing route, and provide a keyboard-first admin frame.
- **Tokens:** `layout.header-height` (52px), `layout.header-height-mobile` (48px), `layout.bottom-nav-height` (56px), `layout.sidebar-width` (220px), `layout.container-max`; grid 12/8/4, gutters `layout.gutter` (16px; 12px on 4 columns); page insets `spacing.ext-16` / `spacing.7` / `spacing.ext-32`; `layout.section-gap[-mobile]`; cards `radius.md`, buttons/badges `radius.lg`. Type: `typography.label-md`, `body-sm`, `heading-md`; dates/codes use Geist Mono + tabular nums.
- **Surface:** page `color.surface.base` or `surface.muted`; header, bottom navigation, drawer scrim, and sticky bars are the only glass layers. Use `glass.bg` + `blur.lg` + `glass.border`, fall back to `glass.fallback` without backdrop support and under reduced transparency.
- **Universal interactive states:** default; hover `surface.hover` or `action.primary-hover`; focus-visible `shadow.focus` with an unclipped 2px black ring; active no transform; disabled 50% opacity/no pointer action; loading keeps dimensions and has `aria-busy`; error has visible `status.error-text` copy. Reduce motion to instant color changes.

## `TopNav` and `SkipLink`
**Purpose:** global public/member navigation, with the main content skip target as the first focusable element.

**Anatomy/copy:** `SkipLink` text `Chuyển đến nội dung chính`, target `#main-content`; logo image alt `AWS First Cloud AI Journey Đà Nẵng`; desktop links `Sự kiện` (`/events`), `Nộp bài Speaker` (contextual event CFP route only when an event is selected; otherwise `/events?tab=cfp`), `FAQ` (`/#faq`), right link `Vé của tôi` (`/me`), then avatar menu or `Đăng nhập` / `Tạo tài khoản`. Use `aria-current="page"` for current navigation, not a dark rounded nav chip.

```text
375: [logo lockup 28px................][avatar/menu 44]
     (no text-link row; never allow header children to wrap)
768: [logo 28][Sự kiện][Nộp bài Speaker][FAQ] .... [Vé][avatar]
1440:[logo 32][Sự kiện][Nộp bài Speaker][FAQ] .... [Vé][avatar/menu]
```

**Breakpoints:**
- 375: 4-column, 48px sticky header. Full lockup uses height 28px, `max-inline-size: calc(100% - 60px)`, no fixed minimum width; hide text links, retain an accessible menu button at least 44px. The menu is a `Sheet`, not a wrapping header. Page `min-width: 0`, `overflow-x: clip` only after every flex child has `min-width: 0`; never clip focus rings.
- 768: 8-column, 52px header; inline links may show if they fit, otherwise use the same menu. Header inner max 1280px, 24px inset.
- 1440: 12-column, logo/link group spans 7 and account group 5, 32px inset.

**Keyboard/screen reader:** skip link becomes visible on focus; menu uses `aria-expanded`, `aria-controls`, focus trap and return focus; logo link says `Trang chủ FCAJ`; avatar has accessible name `Mở menu tài khoản`.

## `MobileBottomNav`
**Purpose:** one-handed primary navigation on member/public index pages. Four equal targets: `Trang chủ` (`/`), `Sự kiện` (`/events`), `Vé QR` (`/me/participations`, with text label even if no ticket), `Cá nhân` (`/me`). Use icon + label, `aria-current="page"`, visual target 44px inside the 56px glass bar.

**Visibility:** show only below 768px on `/`, `/events`, `/me`, `/me/participations`, `/me/registrations`, `/me/submissions/:id`, `/settings/notifications`; hide on `/events/:eventId`, `/events/:eventId/apply`, `/admin/*`, auth routes, and the ticket-detail route when its own action bar is shown. It never coexists with `StickyRegisterBar`.

At 375 it spans all 4 columns and content has `padding-block-end: calc(layout.bottom-nav-height + spacing.4)` and matching `scroll-padding-bottom`; at 768/1440 it is `display:none`. In loading/error it remains usable. Long labels do not wrap; icon remains labelled.

## Admin frame: `AdminSidebar`, mobile drawer, `EventSubNav`
**Purpose:** organize the ten legacy flat admin links without changing their paths or query strings. Desktop main content calculates width after 220px sidebar; every table region has its own horizontal scroll and cue, never page scroll (radius finding D2).

**Groups and routes:**
1. **Vận hành:** `Sự kiện` `/admin/events`; `Check-in` `/admin/check-in`.
2. **Duyệt hồ sơ:** `Đăng ký` `/admin/registrations`; `Danh sách chờ` `/admin/waitlist`; `Bài nộp speaker` `/admin/review`.
3. **Cộng đồng:** `Người dùng` `/admin/users`; `Thông báo` `/admin/notifications`.
4. **Hệ thống:** `Cài đặt` `/admin/settings`; `Sức khỏe hệ thống` `/admin/health`; `Nhật ký kiểm toán` `/admin/audit-logs`.

The sidebar has group labels in `typography.caption`, one current text link per route, and no nested card around active links. At 1440 it is a sticky 220px left rail; content uses the remaining 12-column grid. At 768 it remains a collapsible 220px rail. At 375 a 44px `Mở điều hướng quản trị` button opens a left `Sheet` with dialog semantics, scrim (`glass.scrim`), Esc close and focus return. Close after route selection.

`EventSubNav` appears on `/admin/events/:eventId` and children. It is a horizontally scrollable tablist on 375/768 and a single 12-column row at 1440: `Tổng quan` `/admin/events/:eventId`; `Hàng chờ duyệt` `/admin/registrations?event_id=:eventId&status=pending`; `Waitlist` `/admin/waitlist?event_id=:eventId`; `Check-in` `/admin/check-in?event_id=:eventId`; `Submissions` `/admin/review?event_id=:eventId`; `Email` `/admin/notifications?event_id=:eventId`; `Feedback` is disabled with text `Chưa có màn hình phản hồi` because no current frontend route exists. Tabs use pill selection and roving Tab behavior, not a 6px parent bar with a different-radius child.

**Out of scope:** logo SVG cleanup/favicon export, changes to route definitions, authentication semantics, and backend API changes.
