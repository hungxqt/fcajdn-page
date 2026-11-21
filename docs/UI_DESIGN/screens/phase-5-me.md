# Phase 5 — My account

**Concept.** A quiet 960px personal area pins the ticket that matters and keeps historic participation auditable. Applies decisions **#2** (72-hour banner) and #1–#8 styling/route constraints.

## Shared account frame
**Routes/tabs:** `Vé của tôi` `/me`; `Đăng ký & Bài nộp` `/me/participations` (legacy `/me/registrations` continues to resolve to this view); `Lịch sử` `/me/participations?tab=history`; `Hồ sơ` `/settings/notifications` with profile navigation inside `AccountPage`. Do not rename deep links `/me/submissions/:submissionId`, `/me/participations/:participationId/ticket`, `/me/email-change`, or `/me/email-ownership`.

Layout: `layout.reading-max` (960px), page insets 16/24/32px, 4/8/12 grid, 24px mobile / 40px desktop sections. Tabs are semantic `tablist`; at 375 horizontally scroll with visible overflow cue and no wrapping; 768/1440 fit one row. Typography/token/state contract is `DESIGN.md`: Geist, mono times/codes, 6px cards/forms, pill actions, visible 2px focus ring, and default/hover/focus/active/disabled/loading/error states. Data surfaces include loading skeleton, empty message + primary action, retryable alert, and wrapping long titles.

## `/me` — active ticket and overview
**Purpose:** give a registered attendee a dependable ticket before event day.

**API fields:** current entries `RegistrationView.id,status,effective_status,registered_at,waitlist_position,event.id,title,status,starts_at,ends_at`; ticket detail `TicketView.ticket_id,qr_payload,participation_id,participant.name,type,event,title,starts_at,ends_at,timezone,issued_at,admission_status,blocked_reason,check_in_opens_at,check_in_closes_at,checked_in_at`. Types: `RegistrationView`, `RegistrationEventSummary`, `TicketView`, `TicketEventSummary`, `TicketParticipantSummary`, `TicketAdmissionStatus`, `TicketBlockedReason`.

```text
[UpcomingTicketBanner — only eligible 72h ticket]
[ActiveTicketHero: Event title/status ....................]
[ QRCodePanel 220 x 220 ] [date, venue/event facts, mono ticket code]
[ Lưu ảnh vé ] [Mở vé QR]
[Upcoming / recent participation list]
```

375: all 4 columns, ticket text precedes or follows QR without reducing it; QR stays exactly 220×220 in a solid white `QRCodePanel`, quiet zone at least 16px (`spacing.ext-16`), and no glass. Button stays in thumb reach below QR. 768: QR spans 3, information 5. 1440: QR spans 4, information 8. The ticket code is selectable mono with an accessible `Sao chép mã vé`; QR has an adjacent non-visual/visible code alternative, never relies on camera reading alone.

`Lưu ảnh vé` renders an image locally from existing `TicketView` data, has offline-safe copy `Lưu ảnh vé trên thiết bị này`, loading `Đang tạo ảnh…`, and error `Không thể tạo ảnh. Thử lại.` It makes no network request after ticket data has loaded. `UpcomingTicketBanner` appears if `status/effective_status` means approved/registered and `starts_at` is within 72 hours and event has not ended (decision #2): `Sự kiện bắt đầu trong {relative time}. Hãy lưu vé để dùng khi mất mạng.` action `Mở vé QR`. Empty copy: `Bạn chưa có vé sắp diễn ra.` action `Khám phá sự kiện`.

## `/me/participations` and `/me/registrations` — applications and history
**Purpose:** show present application state and a separate evidence-friendly attendance history.

**API fields:** `RegistrationView` fields above plus `cancelled_at,can_cancel_until,application.reason,application.source_type,waitlisted_at,promoted_at,promotion_mode,reviewed_at,review_note`; speaker entries `SpeakerSubmissionView.id,event,topic_title,status,effective_status,review_note,can_edit,submitted_at,reviewed_at`; check-in time from admin/read model `AttendeeView.checked_in_at,check_in_method` where available. Types: `RegistrationApplicationView`, `SpeakerSubmissionView`, `SubmissionEventSummary`, `AttendeeView`, `CheckInMethod`.

375: each participation is a 4-column `TicketCard`/row with title, `StatusBadge`, mono date, and a full-width action. 768: list 8; 1440: 12 within 960px. The active `Đăng ký & Bài nộp` tab filters current registrations/submissions; `Lịch sử` contains events ending before now and a `Đã check-in` StatusBadge plus `Check-in lúc {checked_in_at, local GMT+7}`. When no `checked_in_at`, say `Không có bản ghi check-in`, not an inferred absence. Status labels use the fixed `StatusBadge` vocabulary. Empty: `Chưa có lịch sử tham gia.` + `Xem sự kiện`; loading/error follow shared contract. Long `review_note` expands with `Đọc thêm`.

## Deep links and profile
`/me/participations/:participationId/ticket` uses the same `ActiveTicketHero` anatomy, with `Quay lại Vé của tôi`. `/me/submissions/:submissionId` uses the existing submission data and returns to `Đăng ký & Bài nộp`; preserve edit/file actions. Profile/notification views retain current behavior but use the shared 960px frame and tab navigation.

**Keyboard/screen reader:** tab arrow navigation and Tab escape follow ARIA tabs; QR image has meaningful alt `Mã QR vé {ticket_id}` and text ticket-code equivalent; save/copy results announce in a polite live region; disabled actions state why. **Out of scope:** ticket backend changes, offline check-in, a user-wide attendance endpoint, and changing email/QR-linked routes.
