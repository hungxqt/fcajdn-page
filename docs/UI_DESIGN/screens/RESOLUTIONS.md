# Screen spec resolutions (binding)

Lead decision, 2026-11-20, under the owner's delegation. Read this file together with the phase files; where they disagree, this file wins.

1. Every "suggested fix" in `review-d-screens.md` (findings F-01 to F-26 and the F-27 wording note) is adopted as written, with the choices below.
2. F-08 waitlist: show `Rời danh sách chờ` only if the frontend already has a cancel call for waitlisted registrations (check `frontend/src` for the cancel endpoint and `RegistrationView.can_cancel_until`); otherwise no button.
3. F-18: if `GET /api/v1/admin/speaker-submissions` (or the endpoint the review page calls) accepts `event_id`, pass it; if not, filter client-side on `event.id` of the loaded page and show the note `Đang lọc trong trang hiện tại`.
4. F-23(c) FAQ: no invented policy text. The homepage FAQ section is not rendered until the owner provides content; keep the component and an empty `faqItems` array in one file (`frontend/src/content/faq.ts`).
5. F-16: decisions.md wins over DESIGN.md: banner 72h, header 52px (48px mobile), full logo at 28px on mobile (no compact mark), no Feedback tab in EventSubNav. The Phase 3 PR updates DESIGN.md to match and logs it in its change section.
6. Routes not in any phase file (`/login`, `/register`, `/verify-email`, `/forgot-password`, `/reset-password`, `/unsubscribe`, `/account-suspended`, `*`): no new layout. They get the new shell (Phase 3) and the new primitives (Phase 2): a centred card, 4/6/6 columns at 375/768/1440, `display-lg`/`heading-lg` title rule from F-14, primary pill button, inputs from Phase 2.
7. StatusBadge mapping (F-07) lives in `frontend/src/components/ui/status-badge.tsx` as the single source; `effective_status` is shown only when it differs from `status` and equals `expired`; otherwise `status` drives the badge.
