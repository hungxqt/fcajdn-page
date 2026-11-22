# Phase 4 — Public screens

**Concept.** A text-first event schedule lets visitors find a date, understand availability, and take one clear action. Decisions **#1** text-only event rows, **#3** API-visible address/online-link behavior, **#5** retained secondary calendar, and **#6** compact real-data homepage are fixed.

## Shared public rules
All screens use `layout.container-max`, 12/8/4 grids, insets 32/24/16px, gap `layout.section-gap` (40px) or `layout.section-gap-mobile` (24px), cards `radius.md`, and pill actions `radius.lg`. Use `heading-lg` for page titles, `heading-md` for sections, `body-md/body-sm`, caption for labels, and mono/tabular numerals for dates. Cards use `shadow.card`, never glass. Every data view has skeleton (`surface.muted`, no layout shift), empty sentence + one primary action, retryable `role=alert` error, and long text wraps/truncates without horizontal page scroll. All controls ship default/hover/focus-visible/active/disabled/loading/error as specified in `DESIGN.md`.

## `/` — compact homepage
**Purpose:** introduce FCAJ and route visitors to a real upcoming event or the complete schedule.

**API fields:** `ListResponse<EventSummaryView>.meta.total_items` from `GET /events` for `Sự kiện sắp tới`, and from `GET /events?status=completed&page_size=1` for `Sự kiện đã tổ chức`; feed fields `EventSummaryView.id,title,starts_at,ends_at,timezone,location,registration_window,speaker_application_window`. Cite types `ListResponse`, `PageMeta`, `EventSummaryView`, `LocationView`, `RegistrationWindowView`, `SpeakerApplicationWindowView`.

```text
[CommunityHeaderBar: H1 + one sentence]
[ KPI: Sự kiện sắp tới | Sự kiện đã tổ chức ]
[ Sắp diễn ra .................... Xem tất cả ]
[ date ] [ EventRowCard ]
[ CFP đang mở: Nộp đề xuất speaker ]
[ FAQ accordion ]
```

375: one 4-column stack, KPI cells 2+2, feed one column. 768: 8-column, header 8, KPI 4+4, feed 8. 1440: header/feed span 8 (centered), KPI four visual cells but only the two API-backed values render; do not invent remaining numbers. Copy: `Sự kiện cho cộng đồng AWS, Cloud và AI tại Đà Nẵng`; `Xem lịch sự kiện`; `Chưa có sự kiện sắp tới.` / `Chưa tải được sự kiện. Thử lại.`. FAQ is keyboard accordion. Out: aggregate metrics not available from the API and a new stats endpoint.

## `/events` — discovery
**Purpose:** scan events by date, intent, and availability.

**API fields:** `ListResponse<EventSummaryView>.data/meta`; all row fields `id,title,status,starts_at,ends_at,timezone,location.type,location.venue_name,location.venue_address,capacity,registered_count,seats_remaining,registration_window.is_open/waitlist_available,speaker_application_window.is_open`. Types: `ListResponse`, `PageMeta`, `EventSummaryView`, `EventStatus`, `LocationView`, `RegistrationWindowView`, `SpeakerApplicationWindowView`.

```text
[Tabs: Sắp diễn ra | Mở CFP | Đã diễn ra] [Danh sách|Lịch]
[Tìm sự kiện.................................................]
[QuickFilterBar: Trực tiếp | Trực tuyến | Hybrid | Còn chỗ]
[ THU 20.11 ] | [EventRowCard title, place, capacity, CTA]
[              | [EventRowCard ...] ]
```

375: 4 cols; tabs and view toggle form separate full-width rows; search 4; `QuickFilterBar` is horizontal scroll with visible end fade/cue, chips 44px touch targets; date becomes inline above its rows. 768: date marker spans 2, list 6. 1440: date marker sticky spans 2 and list spans 10. `DateGroupedEventList` has semantic date headings and list items. `EventRowCard` is one whole-card link, has no thumbnail (decision #1), mono date/time, text address as API returns (decision #3), and status text/icon. Tabs map query `tab=upcoming|cfp|past`; List/Calendar maps `view=list|calendar`, default list; retain FullCalendar as a secondary token-reskinned view (decision #5). Empty: `Không có sự kiện phù hợp. Xóa bộ lọc để xem lại.` plus `Xóa bộ lọc`; loading skeleton; error retry `Tải lại`.

## `/events/:eventId` — event detail
**Purpose:** make participation status and the next permitted action unmistakable.

**API fields:** `EventView` extends `EventSummaryView`: `description,viewer.participation,viewer.can_register_as_attendee,viewer.can_join_waitlist`; program `PublicProgramItemView.submission_id,topic_title,topic_description,tags,estimated_duration_minutes,session_starts_at,session_ends_at,session_room,display_order,speaker,shared_slide`; types `EventView`, `EventViewerView`, `ViewerParticipationView`, `PublicProgramItemView`, `PublicSpeakerView`, `PublicSharedSlideView`.

```text
1440: [left 7: badges, H1, summary, AgendaList, SpeakerCard, venue]
      [right 5: sticky EventActionCard: date/place/capacity/CTA]
375:  [H1 + facts] [EventActionCard content] [agenda/speakers/venue]
      [StickyRegisterBar: status + primary CTA]
```

375: all 4 columns; decision-first facts and action appear before long description; 68px sticky bar and `scroll-padding-bottom:84px`. 768: 8-column, content 5/action 3 where readable; 1440 7/5. `CapacityMeter` exposes text `Còn {seats_remaining}/{capacity} chỗ`, never color alone. Venue displays `venue_name`, `venue_address` because it is public by backend design (decision #3); online has `online_url` only when non-null, otherwise `Online — link hiện sau khi được duyệt`.

CTA labels: eligible attendee `Đăng ký`; full + `can_join_waitlist` `Tham gia danh sách chờ`; registered attendee `Mở vé QR`; pending `Đang chờ duyệt`; waitlisted `Bạn đang ở vị trí {waitlist_position} trong danh sách chờ`; rejected/cancelled/registration closed `Đã đóng`; completed/cancelled event `Sự kiện đã kết thúc` / `Sự kiện đã hủy` disabled. When speaker window open show secondary `Nộp bài Speaker` to `/events/:eventId/apply`. `AgendaList` and `SpeakerCard` handle no program (`Chương trình sẽ được cập nhật.`), loading and error; cards are not glass. Out: client-side hiding of addresses and any change to eligibility.

## `/events/:eventId/apply` — attendee and speaker
**Purpose:** submit the shortest permitted application while preserving a recoverable speaker draft.

**API fields:** attendee `RegistrationApplyPayload.reason`; profile prefill `UserView.name,email`; speaker `SubmissionPayload.topic_title,topic_description,speaker_bio,tags,estimated_duration_minutes,notes_to_admin,speaker_share_slides,attendee_fallback_requested,attendee_fallback_reason`; deadline `EventView.speaker_application_window.closes_at/is_open`; types `RegistrationApplyPayload`, `UserView`, `SubmissionPayload`, `EventView`, `SpeakerApplicationWindowView`.

375/768/1440: single reading form column, 4/6/6 centered columns. Card padding 20px mobile/24px larger. Attendee mode has visible readonly `Họ tên`, `Email`, textarea `Lý do tham gia` and one primary `Gửi đăng ký`; max three API-configured custom questions appear below core fields, each labelled and described. Confirmation says `Đã gửi đăng ký. Chúng tôi sẽ thông báo kết quả qua email.`

Speaker mode is `SpeakerWizardStepper`: (1) `Nội dung bài nói` title, description, tags, duration; (2) `Hồ sơ diễn giả` bio and optional attendee fallback; (3) `Xác nhận` review + consent. Step count is text `Bước 1/3`, not color only. `Lưu nháp` appears each step and autosaves locally after 150ms idle with status `Đã lưu nháp lúc …`; on failure `Không thể lưu nháp trên thiết bị này.` with retry/export copy. Deadline copy `Nhận đề xuất đến {formatted closes_at} GMT+7`; after close disable submit and announce `Đợt nhận đề xuất đã đóng.`. Validate on blur/submit; error messages connect with `aria-describedby`, focus first invalid field. Out: a backend draft endpoint, more than three custom questions, and new routes.
