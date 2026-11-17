# Events Calendar Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Execution boundary:** This document is a plan only. The user explicitly requested: “DO NOT IMPLEMENT NOW, just create the plan file”. Do not execute the steps until implementation is separately requested. The skill names above come from the planning template; resolve the installed equivalent before future execution and do not assume an unavailable skill exists. No delegation, installation, source edits, migrations, tests, commits, or deployment are authorized by creation of this document.

**Goal:** Add a public calendar to the existing Events page so visitors can browse upcoming, ongoing, and past events by month, with an agenda on small screens.

**Architecture:** Extend `/events` with a Cards/Calendar switch and share existing search, public event data, and detail navigation. Use FullCalendar for month and agenda rendering, with a separate adapter and range loader; extend API-14 with explicit public-status selection and opt-in interval-overlap filtering. Preserve the existing API defaults and card pagination.

**Tech Stack:** Existing React 19, TypeScript, Vite, React Router, Vitest/Testing Library, CSS tokens, Rust/Loco, SeaORM, PostgreSQL; add FullCalendar React v7 and its required Temporal peer dependency during implementation.

**Spec:** The feature requirements and proposed contracts are in this document, based on the preceding calendar recommendation. Existing baseline: `docs/SYSTEM_DESIGN.md` §8.5.2 (API-14), §8.11 (screens and date presentation), and `docs/UI_DESIGN/DESIGN.md`. Calendar changes below are **Proposed**, not implemented contracts. Do not relabel historical system-design milestones as implemented by writing this plan.

## Global constraints

- User instruction: “DO NOT IMPLEMENT NOW, just create the plan file”.
- Follow `AGENTS.md`, `.claude/skills/loco/SKILL.md`, and `doctrine.md`; check `api-index.md` before using unfamiliar Loco APIs.
- “Generate, then edit.” No new backend controller, route, model entity, migration, or worker is needed here. If that scope changes later, use the Loco generator.
- “Use the batteries.” Reuse the current database, pagination, DTOs, API client, and test harness.
- “Fat model, slim controller.” Put the touched listing predicates and domain filter validation on the event model; keep controllers as parsing/rendering adapters.
- Keep `vi-VN` date presentation and `Asia/Ho_Chi_Minh` calendar positioning, using `DEFAULT_DISPLAY_TIME_ZONE` from `frontend/src/lib/format.ts`. Do not show IANA timezone labels in the interface.
- Preserve event instants and event-specific `timezone` fields; do not change Admin editing or serialize shifted display times back to the server.
- Use existing Geist typography and CSS tokens. No replacement design system or color-only status communication.
- Public results must exclude drafts, even when an Admin calls the public endpoint.
- Calendar text is escaped React content. No HTML injection, external event URLs, private meeting links, attendee data, or new public fields.
- Keep API numbering: this is an additive API-14 extension, with explicitly documented effects on the shared API-30 query parser.
- Repository checks for future implementation: `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, `cargo test`; frontend tests, lint, and build.

## 1. Current repository evidence

Inspected on 2026-11-17; recheck these files before implementation because the repository may change.

| Existing file | Relevant behavior |
|---|---|
| `frontend/src/pages/public/EventsDiscoveryPage.tsx` | `/events` renders cards, requests 12 records per page, keeps search/status/location/sort/page in URL parameters. Its “all” option currently omits `status`. |
| `src/controllers/events.rs` | `EventListQuery` accepts status, from/to, location, search, sort, and page; reused by the Admin controller. |
| `src/services/events.rs` | Missing public status becomes `published`; missing `from` for published becomes now. Date predicates currently apply only to `starts_at`. Public listing rejects an unspecified parsed status. |
| `src/models/events.rs` | Event domain enums and model implementation; appropriate home for the touched listing rules. |
| `src/extractors/listing.rs` | Existing page size limit is 100. |
| `src/views/events.rs` and `frontend/src/types/api.ts` | `EventSummaryView` already has id, title, status, starts/ends, timezone, and location. |
| `frontend/src/lib/format.ts` | Shared Vietnamese display formatting with a fixed Vietnam display zone. |
| `frontend/src/App.tsx` | Existing `/events` and `/events/:eventId` routes; the root redirects rather than providing a separate homepage. |
| `tests/requests/events_read.rs` | Existing default-status, date-boundary, pagination, and privacy tests; contains reusable request helpers. |
| `frontend/vite.config.ts` | Vitest uses jsdom; real calendar geometry still needs browser verification. |

Consequences: simply placing the current 12 cards into a calendar would omit events. Omitting `status` does not mean all public events. Filtering only on start time misses an event that began before the visible range and is still running.

## 2. Product scope and interaction

### First release

1. Keep `/events` opening in Cards mode when no `view` parameter exists.
2. Add a `Thẻ` / `Lịch` segmented switch. Calendar URLs are shareable, for example `/events?view=calendar&month=2026-11&period=all&status=all`.
3. Calendar starts at the current Vietnam month; Monday is the first weekday.
4. At widths of 768px and above, initially use a month grid. Below 768px, initially use a monthly agenda grouped by date. Provide `Tháng` / `Danh sách` controls on larger screens; keep agenda on narrow screens to avoid horizontal scrolling.
5. Toolbar: previous month, month/year heading, next month, `Hôm nay`. Changing the month preserves search and filters. “Today” selects the current Vietnam month and scrolls the agenda toward today when present.
6. Show time and title in calendar entries. Click or keyboard-activate an entry to open `/events/:eventId`. Use a normal internal link so modified-click/open-in-new-tab remains possible.
7. Limit dense day cells to three visible events and provide a keyboard-operable `+N sự kiện` disclosure. The expanded list exposes every event and returns focus to its trigger on close.
8. Multi-day events span every intersected day. An event ending exactly at midnight does not occupy the next day. Keep actual timestamps in data; do not invent all-day events.
9. Retain title search and location-type filtering. Search still requires 2–100 characters; the existing API searches titles, so update the current placeholder that also promises location search.
10. Calendar adds the period filter below. It applies to the loaded visible range, not the entire event archive; say `Trong khoảng ngày đang xem` near the filters. Previous/next month navigates history.
11. Calendar status options: `Tất cả công khai`, `Đã công bố`, `Đã hoàn thành`, `Đã hủy`. Default to all when entering Calendar mode without an explicit status. Keep an explicitly selected status when switching modes.
12. Calendar period defaults to `all`, so users see both past and upcoming entries in the chosen month. Do not label publication status as proof that registration is open; existing detail-page registration rules remain authoritative.

| Period | Label | Inclusion rule for non-cancelled events |
|---|---|---|
| `upcoming` | Sắp diễn ra | `now < starts_at` |
| `ongoing` | Đang diễn ra | `starts_at <= now && now < ends_at` |
| `past` | Đã diễn ra | `ends_at <= now` |
| `all` | Tất cả thời điểm | All matching public events in the visible range |

Cancellation takes precedence in display: cancelled events show `Đã hủy`, not an “ongoing” badge, and appear only for `period=all`. Selecting `status=cancelled` resets period to `all` and disables the period control with explanatory text. A direct URL with cancelled status and another period is normalized to `all` with history replacement. Published events whose end time has passed still belong to Past, even before the completion worker runs. These classifications never write status changes.

Recalculate period labels on load, every 60 seconds while visible, and when the page regains focus. Clear timers/listeners on unmount. This is minute-level display freshness, not a real-time countdown.

### Loading, errors, and navigation

- Load the complete visible range before showing it as complete. A range change clears old entries under the new month heading and shows a loading state.
- On any page failure, show a retry action; do not silently present a partial calendar as complete or show “no events”.
- Abort requests when month/status/search/location changes or the component unmounts. Ignore superseded responses even if the transport fails to abort.
- Empty copy: `Không có sự kiện trong khoảng ngày này`; offer reset filters and next-month navigation.
- Browser Back/Forward restores view, month, period, status, location, and search. Synchronize the search input with URL changes; its current initial-only state needs attention.
- Cards keep their current status-based listing, sort, and pagination. Calendar-specific `period` and `month` do not silently filter Cards. Hide card sort and pagination controls in Calendar mode.
- On switching Cards to Calendar, preserve shared filters, reset card page, and initialize missing calendar parameters. Returning to Cards preserves shared filters and resets page to 1; no route changes are needed.

### Outside this release

Homepage section, a separate `/calendar` route, personal calendars, reminders, ICS/Google export, recurring events, week/hour scheduling, drag/drop/resizing, event creation from calendar cells, and Admin calendar editing. A homepage section is optional follow-up work because this repository does not currently have that page.

## 3. Proposed API-14 contract

Reuse `GET /api/v1/events` and the existing `{ data: EventSummaryView[], meta }` response.

| Parameter | Proposed semantics |
|---|---|
| `status` | Add literal `all`, meaning exactly `published`, `completed`, and `cancelled`. Omitted status still means `published`. Do not add `all` to the persisted `EventStatus` enum. |
| `date_mode` | Add `starts` (default) and `overlap`. Unknown values return `400 validation_failed`, field `date_mode`, code `invalid_date_mode`. |
| `from`, `to` with `starts` | Preserve current inclusive start/exclusive end predicates on `starts_at` and legacy defaults. |
| `from`, `to` with `overlap` | Require both RFC3339 bounds, `from < to`, and duration no greater than 62 days. Predicate: `starts_at < to AND ends_at > from`. Do not inject a default `from=now` in this mode. |
| Other filters | Existing title search, location, stable sorting, and pagination intersect the date/status predicates. |

Overlap errors: missing bound uses its field and code `required`; malformed datetime retains `invalid_datetime`; equal/reversed bounds use field `to`, code `invalid_date_range`; range longer than 62 days uses field `to`, code `range_too_large`. Defaults and validation for legacy `date_mode=starts` requests remain unchanged, including existing reversed-range behavior.

Example request, with dates shown before URL encoding:

```text
GET /api/v1/events?status=all&date_mode=overlap
  &from=2026-11-01T00:00:00%2B07:00
  &to=2026-12-01T00:00:00%2B07:00
  &sort=starts_at&page=1&page_size=100
```

Use the calendar's actual requested range for grid mode, including adjacent-month cells, rather than assuming the example's first-to-first range. Preserve exclusive range ends.

Public safety: apply the explicit public-status allowlist at the model query boundary on every public list, independently of the selected status. `status=draft` remains rejected; authentication as an Admin does not broaden this public query. Keep the existing summary serializer and its privacy protections.

Shared Admin parser: accept `date_mode=overlap` under the same bounded-range rules when explicitly requested. Keep absent Admin status meaning all statuses, including drafts. Reject literal `status=all` on Admin requests as before; it is the new public-only selection. Existing Admin requests omit these new options and retain their behavior.

No migration is planned. Measure a representative overlap query before proposing an index. Do not add an index without query-plan evidence.

## 4. File and interface map

Paths below are planned changes, not changes made when this file was created.

| Action | Path | Responsibility |
|---|---|---|
| Modify | `src/models/events.rs` | Listing criteria, typed status/date modes, parsing rules, and database finder. |
| Modify | `src/services/events.rs` | Delegate existing listing calls to the model; re-export moved listing types to preserve callers. |
| Modify | `src/controllers/events.rs` | Add `date_mode` forwarding to the shared query DTO. |
| Extend tests | `tests/requests/events_read.rs`, `tests/models/events.rs` | API compatibility, overlap boundaries, all-public safety, model validation. |
| Modify | `frontend/package.json`, `frontend/package-lock.json` | FullCalendar and required peer dependency only. |
| Create | `frontend/src/lib/eventCalendar.ts` | Calendar URL normalization, period classification, and event adapter. |
| Create | `frontend/src/lib/eventCalendarApi.ts` | Fetch all pages for one bounded visible range. |
| Create | `frontend/src/components/events/EventsCalendar.tsx` | Calendar toolbar, rendering, request lifecycle, and responsive agenda. |
| Create | `frontend/src/components/events/events-calendar.css` | Scoped calendar styling using app tokens. |
| Modify | `frontend/src/pages/public/EventsDiscoveryPage.tsx` | View switch, shared filters, URL synchronization, explicit `status=all`. |
| Create tests | `frontend/src/lib/__tests__/eventCalendar.test.ts`, `frontend/src/lib/__tests__/eventCalendarApi.test.ts` | Timestamp, adapter, URL, pagination, and cancellation contracts. |
| Create tests | `frontend/src/components/__tests__/EventsCalendar.test.tsx`, `frontend/src/components/__tests__/EventsDiscoveryCalendar.test.tsx` | User interactions, navigation, errors, and integration. |
| Modify during implementation | `docs/SYSTEM_DESIGN.md` | Additive API/UI contracts and actual verification evidence; preserve history. |

Keep `EventSummaryView` unchanged. Frontend-only selection types belong in `eventCalendar.ts`, not the persisted API status union:

```ts
export type PublicEventStatus = 'published' | 'completed' | 'cancelled' | 'all';
export type CalendarPeriod = 'all' | 'upcoming' | 'ongoing' | 'past';
export type EventPhase = Exclude<CalendarPeriod, 'all'> | 'cancelled';
export interface CalendarRange { from: string; to: string }
export interface CalendarFilters {
  status: PublicEventStatus;
  locationType: '' | LocationType;
  q: string;
}
export interface CalendarUrlState extends CalendarFilters {
  view: 'cards' | 'calendar';
  month: string; // validated YYYY-MM, years 0001–9999
  period: CalendarPeriod;
}
export type CalendarEventSource = Pick<EventSummaryView,
  'id' | 'title' | 'status' | 'starts_at' | 'ends_at'>;
```

Planned exports, with `EventSummaryView` and `LocationType` imported from `../types/api`:

```ts
// eventCalendar.ts
getEventPhase(event: CalendarEventSource, nowMs: number): EventPhase;
matchesCalendarPeriod(event: CalendarEventSource, period: CalendarPeriod, nowMs: number): boolean;
getCalendarMonth(now: Date): string; // Intl in DEFAULT_DISPLAY_TIME_ZONE
readCalendarUrl(params: URLSearchParams, now: Date): CalendarUrlState;
toCalendarEvent(event: CalendarEventSource): {
  id: string; title: string; start: string; end: string;
  allDay: false; url: string;
};

// eventCalendarApi.ts
fetchCalendarEvents(
  range: CalendarRange,
  filters: CalendarFilters,
  signal: AbortSignal,
): Promise<EventSummaryView[]>;
```

Component interface:

```ts
interface EventsCalendarProps {
  month: string;
  period: CalendarPeriod;
  filters: CalendarFilters;
  onMonthChange: (month: string) => void;
}
```

The parent owns URL state. The calendar owns responsive subview selection, current visible range, load/retry state, and its clock. Callback-triggered month changes write the URL only when the month actually differs; browser navigation drives `gotoDate` only when needed, preventing feedback loops.

## 5. Implementation tasks

### Task 1: Extend the listing contract without changing legacy defaults

**Files:** model, service, controller, and backend tests from the map above.

**Consumes:** `EventListQuery`, `RawEventFilter`, `EventFilter`, `ListScope`, `EventSort`, `PageParams`, existing summary serializer.

**Produces:** additive API-14 contract in §3 and `Model::find_list_page(db, scope, filter, page)` returning the existing `PageResponse<Model>`.

- [ ] Add request regressions for explicit `status=all`, draft exclusion, missing status defaults, Admin defaults, and overlap boundaries. Use `request::<App, _, _>`, `#[serial]`, and existing `event_at`, `insert_event`, `get`, and `ids` helpers.

  Representative test, inside `tests/requests/events_read.rs` where helpers already exist:

  ```rust
  #[tokio::test]
  #[serial]
  async fn calendar_all_public_excludes_drafts() {
      request::<App, _, _>(|request, ctx| async move {
          let (owner, _) = admin(&request, &ctx, "calendar@example.com").await;
          let public = event_at(&ctx, &owner, "published", "Future", 48, &[]).await;
          let past = event_at(&ctx, &owner, "completed", "Past", -48, &[]).await;
          let cancelled = event_at(&ctx, &owner, "cancelled", "Cancelled", 72, &[]).await;
          let draft = event_at(&ctx, &owner, "draft", "Private", 96, &[]).await;
          let (status, body) = get(&request, None, BASE, &[("status", "all")]).await;
          assert_eq!(status, 200, "{body}");
          let result = ids(&body);
          assert!(result.contains(&public));
          assert!(result.contains(&past));
          assert!(result.contains(&cancelled));
          assert!(!result.contains(&draft));
          assert_eq!(result.len(), 3);
      }).await;
  }
  ```

- [ ] Run `cargo test calendar_all_public_excludes_drafts` in the existing test environment. Expect the new `all` request to fail before implementation. Ensure test database configuration targets the disposable test databases described in `README.md`.
- [ ] Move the cohesive listing types/parsing and `list_rows` query body from the service into the existing event model. Re-export `EventFilter`, `RawEventFilter`, `ListScope`, and `EventSort` from `services::events` so existing callers and concurrency tests keep compiling. Keep other event operations in place.
- [ ] Add separate query-selection and date-mode types; do not overload `None` to mean both unrestricted Admin data and all public data:

  ```rust
  #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
  pub enum EventStatusSelection {
      #[default]
      AnyInternal,
      Exact(EventStatus),
      AllPublic,
  }

  #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
  pub enum EventDateMode {
      #[default]
      Starts,
      Overlap,
  }
  ```

  Replace the parsed status field with `EventStatusSelection`; add `date_mode` to raw and parsed filters. Public parsing must never produce `AnyInternal`. The model finder rejects `AnyInternal` and `Exact(Draft)` under `ListScope::Public`, then always applies the public allowlist. Admin parsing maps missing status to `AnyInternal` and rejects literal `all`.

- [ ] Implement §3 validation before database access. Apply overlap predicates with bound SeaORM expressions:

  ```rust
  // Only after validating both overlap bounds.
  select = select
      .filter(Column::StartsAt.lt(to.fixed_offset()))
      .filter(Column::EndsAt.gt(from.fixed_offset()));
  // Always add this restriction for ListScope::Public.
  select = select.filter(Column::Status.is_in([
      "published", "completed", "cancelled",
  ]));
  ```

  Retain the existing escaped/bound title search and stable `starts_at, id` ordering. Existing public and Admin service functions delegate to the model finder with their explicit scope; Admin authorization remains in its current place. Verify SeaORM/Loco method signatures against the local indexes before coding.

- [ ] Add `date_mode: Option<String>` to `EventListQuery` and forward it in the `RawEventFilter` literal. No new route or entity is introduced.
- [ ] Run `cargo test requests::events_read` and `cargo test models::events`. Require legacy tests plus the acceptance matrix in §6 to pass. Review the diff for accidental changes to other service operations.

### Task 2: Define frontend time and URL behavior with executable examples

**Files:** create `eventCalendar.ts` and `eventCalendar.test.ts`; read, but do not rewrite, shared `format.ts`.

**Consumes:** `EventSummaryView`, `LocationType`, `DEFAULT_DISPLAY_TIME_ZONE`.

**Produces:** the frontend types/functions in §4.

- [ ] Write boundary and timezone tests first:

  ```ts
  import { describe, expect, it } from 'vitest';
  import { getCalendarMonth, getEventPhase, toCalendarEvent } from '../eventCalendar';

  const event = {
    id: 'event-1', title: '<img src=x onerror=alert(1)>', status: 'published' as const,
    starts_at: '2026-11-30T17:00:00Z', ends_at: '2026-11-30T18:00:00Z',
  };

  describe('calendar instants', () => {
    it('uses half-open time intervals', () => {
      expect(getEventPhase(event, Date.parse('2026-11-30T16:59:59Z'))).toBe('upcoming');
      expect(getEventPhase(event, Date.parse(event.starts_at))).toBe('ongoing');
      expect(getEventPhase(event, Date.parse(event.ends_at))).toBe('past');
    });
    it('uses the Vietnam month across a UTC boundary', () => {
      expect(getCalendarMonth(new Date('2026-11-30T17:00:00Z'))).toBe('2026-12');
    });
    it('keeps the original event instants and an internal link', () => {
      expect(toCalendarEvent(event)).toEqual({
        id: event.id, title: event.title, start: event.starts_at, end: event.ends_at,
        allDay: false, url: '/events/event-1',
      });
    });
  });
  ```

- [ ] Run `npm.cmd --prefix frontend test -- src/lib/__tests__/eventCalendar.test.ts`; expect missing exports to fail initially.
- [ ] Implement the phase predicates in §2 with cancellation precedence. Throw a controlled data error for non-finite timestamps or `ends_at <= starts_at`, rather than silently dropping malformed records.
- [ ] Implement the adapter as a projection of original ISO strings. Construct the link from the event ID with `encodeURIComponent`; never use a server-provided external URL or HTML. Event titles remain ordinary strings for escaped rendering.
- [ ] Implement `getCalendarMonth` with `Intl.DateTimeFormat(...).formatToParts` and the shared timezone, not browser-local `getMonth()` or a UTC ISO substring. Parse URL month strictly; reject year 0000, impossible months, and extra trailing text. Invalid values fall back to the current Vietnam month.
- [ ] Implement URL parsing: allowlist view/status/period/location; trim `q`, enforce the 100-character client limit, and omit search from API requests below two characters. Normalize conflicting cancelled/period selections. Preserve unrelated URL parameters when the parent writes an update.
- [ ] Extend tests for December/January, leap February, invalid URLs, cancelled precedence, a past published event, and UTC/host-timezone independence. Run the focused test again and require all cases to pass.

### Task 3: Load a complete bounded range and reject partial results

**Files:** create `eventCalendarApi.ts` and `eventCalendarApi.test.ts`.

**Consumes:** `CalendarRange`, `CalendarFilters`, `apiFetch`, `ListResponse<EventSummaryView>`.

**Produces:** `fetchCalendarEvents(range, filters, signal)`.

- [ ] Mock `apiFetch` in Vitest. Test a first page with `meta={page:1,page_size:100,total_pages:2,total_items:101}` followed by page 2 with one remaining event. Assert 101 unique IDs, explicit `status=all`, `date_mode=overlap`, unchanged bounds, and both calls receiving the signal.
- [ ] Add failure cases: second page rejects, signal aborts between pages, metadata changes during the load, duplicate IDs, total above 5,000, and a new range supersedes an old load. Test that the loader rejects rather than returning a partial array. Use `expect(...).rejects` for the error paths.
- [ ] Run `npm.cmd --prefix frontend test -- src/lib/__tests__/eventCalendarApi.test.ts`; expect failure before the loader exists.
- [ ] Implement sequential page loading through existing `apiFetch` using this query shape:

  ```ts
  const query = {
    status: filters.status,
    date_mode: 'overlap',
    from: range.from,
    to: range.to,
    location_type: filters.locationType || undefined,
    q: filters.q.length >= 2 ? filters.q : undefined,
    sort: 'starts_at',
    page,
    page_size: 100,
  };
  ```

  Start at page 1; validate positive/consistent metadata; check `signal.aborted` before each call. Collect unique IDs, traverse through `meta.total_pages`, and verify the collected count matches the first page's `total_items`. Permit the backend's empty-list metadata convention when `total_items=0`. Reject duplicate IDs or changing totals with `Danh sách sự kiện đã thay đổi. Vui lòng tải lại.` Never turn `status=all` into an omitted value.

- [ ] Bound a load to 50 pages / 5,000 events. If the first page exceeds that limit, make no further requests and show `Có quá nhiều sự kiện trong khoảng này. Hãy thêm bộ lọc.` This is an explicit incomplete/error state, never a silently truncated calendar. Keep the API's existing page-size limit of 100.
- [ ] Run focused tests and inspect all-page failure behavior. There is no new cache package. Offset pagination is not a database snapshot: same-count concurrent edits can still change membership between pages; retry/reload is the first-release recovery. Do not claim snapshot consistency.

### Task 4: Build the calendar and responsive agenda

**Files:** package manifests, `EventsCalendar.tsx`, `events-calendar.css`, `EventsCalendar.test.tsx`.

**Consumes:** props and helper interfaces from §4, range loader, existing `LoadingState`, `EmptyState`, `Alert`, and shared date formatters.

**Produces:** a reusable, read-only month/agenda component with internal detail links.

- [ ] Verify the selected FullCalendar release and peer requirements before installation. The official docs inspected for this plan describe v7, React 17–19 support, and v7.1.5. Check `npm.cmd view @fullcalendar/react@7.1.5 peerDependencies` and `npm.cmd view temporal-polyfill version`; choose a compatible exact peer version and record both resolved versions in the lockfile. Do not copy v6 package names into v7 code. This is a dependency-resolution step for future execution, not an installation performed for this plan.
- [ ] Add component tests for loading, retry, empty range, rendered links, malicious title text, cancelled labels, and stale-request suppression. Mock the calendar adapter in orchestration tests to emit controlled `datesSet` ranges; keep real-library behavior for browser checks in Task 6.
- [ ] Install the verified exact versions during implementation. Use standard month/list functionality only. Lazy-load the calendar component from the discovery page so Cards mode does not eagerly download its library and styles.
- [ ] Implement the renderer using v7 entry points and the selected v7 theme/skeleton CSS. The configuration contract is:

  ```tsx
  <FullCalendar
    plugins={[themePlugin, dayGridPlugin, listPlugin]}
    initialView={isNarrow ? 'listMonth' : 'dayGridMonth'}
    initialDate={`${month}-01`}
    timeZone={DEFAULT_DISPLAY_TIME_ZONE}
    locale="vi"
    firstDay={1}
    editable={false}
    selectable={false}
    headerToolbar={false}
    dayMaxEvents={3}
    events={calendarEvents}
    datesSet={handleDatesSet}
  />
  ```

  Import the Vietnamese locale according to the selected release's locale guide. `calendarEvents` is a memoized projection of fully loaded events after the period filter. `themePlugin`, `dayGridPlugin`, and `listPlugin` refer to imports from `@fullcalendar/react/themes/monarch`, `@fullcalendar/react/daygrid`, and `@fullcalendar/react/list`; import the required skeleton/theme CSS and map theme colors to existing app tokens in the scoped stylesheet. Confirm exact exported names/types against installed declarations.

- [ ] Use `datesSet.startStr` and `endStr` as request bounds. They include the calendar timezone offset, and the end is exclusive. Drive only fetch/navigation state in this callback; use the library's content hooks for rendering. Avoid browser-local extraction from callback Date objects.
- [ ] Implement previous/next/Today and month/agenda controls through the library ref API. Derive URL month from the current view's interval start in the display zone, not the grid's spillover start. Suppress redundant URL writes and duplicate range fetches.
- [ ] Use `matchMedia('(max-width: 767px)')` with a cleaned-up listener. Change to agenda on narrow screens while keeping the selected month; on returning to desktop restore the last desktop subview. Responsive presentation does not replace the user's month or mutate the shareable route.
- [ ] Implement abort cleanup plus request-generation protection; atomically set completed data only after all pages load. A new range clears old entries. Distinguish AbortError from a real failure. Retry loads the current range, not the failed historical range.
- [ ] Render ordinary event links and text status badges; preserve native modified-click behavior. Give all toolbar buttons Vietnamese accessible names, visible focus, and usable touch targets. Scope arrow-key behavior to the calendar widget and preserve normal Tab navigation in the agenda. Check the library's overflow disclosure keyboard/focus behavior rather than assuming it is correct.
- [ ] Add the minute/focus clock refresh from §2. It reclassifies loaded data without refetching every minute. Show registration actions only on the existing detail page, governed by its existing API rules.
- [ ] Run `npm.cmd --prefix frontend test -- src/components/__tests__/EventsCalendar.test.tsx`. Verify no unhandled rejected promises, listener leaks, stale labels, or partial-range displays.

### Task 5: Integrate with the existing discovery page

**Files:** `EventsDiscoveryPage.tsx`, `EventsDiscoveryCalendar.test.tsx`; no new app route.

**Consumes:** calendar component, URL parser, existing card list flow.

**Produces:** `/events` with Cards/Calendar switching and restorable query state.

- [ ] Add integration tests using `MemoryRouter`: no query renders Cards; `view=calendar&month=2026-11&status=all` renders Calendar; switching preserves search/location/status; Back/Forward restores month and search input; card pagination stays independent.
- [ ] Test that card mode's existing “all” option sends `status=all` explicitly after Task 1. Verify no default public request changes when no status/view is specified.
- [ ] Run `npm.cmd --prefix frontend test -- src/components/__tests__/EventsDiscoveryCalendar.test.tsx`; expect new mode assertions to fail before integration.
- [ ] Split rendering and fetch ownership by view. The existing card request effect must stop/abort in Calendar mode; the calendar component owns its range requests. Add lazy loading with a visible fallback:

  ```tsx
  const EventsCalendar = lazy(() => import('../../components/events/EventsCalendar')
    .then((module) => ({ default: module.EventsCalendar })));
  ```

  Use a `Suspense` boundary around Calendar mode. Do not mount a hidden card fetcher or a hidden second calendar for mobile.

- [ ] Add the view switch and calendar period controls with the Vietnamese labels in §2. Write normalized parameters with `URLSearchParams`, resetting `page` on shared filter changes. Keep valid explicit status; use `all` as the calendar default only when status was absent. Preserve month/period when returning to Cards but do not send them to the card API request.
- [ ] Synchronize debounced search with router changes so an old timer cannot overwrite a Back/Forward-restored query. Update the placeholder to `Tìm sự kiện theo tiêu đề (tối thiểu 2 ký tự)...` and enforce the 100-character maximum.
- [ ] Test that selecting cancelled status resets period, changing period only filters the complete range, calendar sort is chronological, and no matches produces the correct range-specific empty state. Navigating to details and back retains the calendar URL.
- [ ] Run the integration tests plus existing date and event-flow tests; verify card links, filters, paging, and registration/detail behavior remain intact.

### Task 6: Validate, document, and prepare a reviewable change

**Files:** implementation files above and `docs/SYSTEM_DESIGN.md` during execution only.

**Consumes:** the integrated feature and test matrix below.

**Produces:** verified implementation, recorded checks, and an accurate additive design update.

- [ ] Run the backend and frontend commands below in the existing local test environment. Record actual outcomes; distinguish infrastructure/startup failures from failed assertions. Do not reset development data or run destructive database cleanup to force a pass.
- [ ] Browser-check the real FullCalendar build at 375px, 768px, and 1440px, plus 200% zoom. Exercise dense dates, long Vietnamese titles, overflow disclosure, narrow-screen agenda, and keyboard-only navigation. Confirm no page-wide horizontal scroll or hidden focused control.
- [ ] Repeat browser checks with host timezone UTC and America/Los_Angeles while the app stays in Vietnam time. An event at `2026-11-30T17:00:00Z` must appear on December 1 at 00:00. Verify multi-day and midnight-exclusive endings.
- [ ] Simulate a slow first range, a quick second range, and failure on page 2. Verify stale responses never replace the new month; failure shows Retry instead of an incomplete calendar or empty state.
- [ ] Verify public responses as guest and Admin never expose drafts or private meeting links for `status=all&date_mode=overlap`. Confirm titles containing markup display literally.
- [ ] Inspect a representative overlap-query plan using the local test database. Record duration and row counts; propose an index only if observed performance requires it. Record the calendar chunk size from the build and confirm it is lazy-loaded; do not invent a performance pass from a unit test.
- [ ] Update `docs/SYSTEM_DESIGN.md` §8.5.2, §8.11 screen mapping, and related acceptance criteria with the new options, timezone rules, public allowlist, 62-day overlap cap, 5,000-item UI guard, and pagination consistency limitation. Keep API-14 numbering and preserve unrelated v1.4–v1.6 statuses/history.
- [ ] Review the final diff for scope and dependency changes. Report validation results and remaining limitations. Create commits or deploy only when separately requested or clearly authorized in the future implementation session.

## 6. Acceptance and regression matrix

| ID | Scenario | Expected result |
|---|---|---|
| CAL-01 | `/events` without query | Existing Cards default and 12-item paging. |
| CAL-02 | Public request without status/date mode | Published events starting from now, matching legacy behavior. |
| CAL-03 | `status=all`, as guest and Admin | Published/completed/cancelled included; draft excluded. |
| CAL-04 | Explicit public draft filter | Existing 400 validation error. |
| CAL-05 | Event starts before range and ends inside it | Included with overlap mode. |
| CAL-06 | Event spans the entire range | Included exactly once in API result. |
| CAL-07 | Event ends exactly at range start | Excluded. |
| CAL-08 | Event starts exactly at range end | Excluded. |
| CAL-09 | Event starts at range start or ends at range end | Included if interval overlap is nonempty. |
| CAL-10 | Missing, malformed, reversed, zero-length, or >62-day overlap range | Specified field/code; no broad fallback query. Exactly 62 days is accepted. |
| CAL-11 | Existing starts-mode date tests and Admin defaults | Unchanged; Admin still sees drafts through its own authorized endpoint. |
| CAL-12 | Published event already ended; worker has not run | Past classification without server mutation. |
| CAL-13 | Exact event start/end boundary | Ongoing at start; Past at end. |
| CAL-14 | Cancelled event during its scheduled interval | Cancelled label; excluded from active time filters. |
| CAL-15 | Vietnam midnight crossing UTC date/month/year | Correct local day/month with original instants preserved. |
| CAL-16 | 101 events in range | All 101 loaded; dense dates disclose remaining entries. |
| CAL-17 | Page 2 fails or metadata changes | Error/retry; no silently complete partial calendar. |
| CAL-18 | >5,000 results | Explicit narrow-filter message; no unbounded request loop. |
| CAL-19 | Rapid month/filter changes | Abort/ignore superseded results and clear stale entries. |
| CAL-20 | Browser Back/Forward and details/back | Correct URL, month, search field, and view restored. |
| CAL-21 | 375px / keyboard / zoom | Usable agenda, controls, and focus; no horizontal overflow. |
| CAL-22 | Markup-looking title and private event fields | Literal text; unchanged public DTO privacy. |
| CAL-23 | Search/location/status intersect overlap | Only matching events; no client filtering of one incomplete page. |
| CAL-24 | Multi-day event ends at midnight | Visible on intersected days only, not the exclusive end day. |
| CAL-25 | React StrictMode mount/unmount and responsive changes | Cleaned listeners/requests, no duplicate active loaders or history loops. |

Future implementation validation commands, run from the repository root unless otherwise noted:

```powershell
# Focused backend checks during Task 1
cargo test requests::events_read
cargo test models::events

# Full backend gates after integration
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test

# Frontend gates after integration
npm.cmd --prefix frontend test
npm.cmd --prefix frontend run lint
npm.cmd --prefix frontend run build

# Final scope/whitespace review
git diff --check
git diff --stat
```

Backend tests require the repository's disposable PostgreSQL/test services; consult `README.md` and `config/test.yaml` without printing secrets. If a test runner cannot start because of environment permissions, report that separately and resolve it using supported local runner configuration; do not count an unstarted test as passed. No commands in this section were executed when creating this plan.

## 7. Delivery and rollback

- Implement in order: backend contract, pure frontend helpers, complete-range loader, calendar component, discovery integration, final validation/documentation.
- Deploy compatible backend support before exposing the calendar UI. The old UI remains compatible with the additive backend contract.
- If rollback is required, revert the calendar UI/dependency changes first. The additive backend options can remain without affecting legacy clients; no data rollback or migration is needed.
- Completion means the acceptance matrix and required checks pass, the real calendar has been visually/keyboard verified, and design docs describe the shipped behavior accurately. This plan's creation does not satisfy implementation completion.

## 8. References and planning notes

- [FullCalendar React documentation](https://fullcalendar.io/docs/react): v7 React integration, peer dependency, plugin entry points, theme CSS, and escaped JSX integration. Recheck version compatibility at implementation time.
- [FullCalendar timeZone](https://fullcalendar.io/docs/timeZone): configure a named display zone; native callback Date objects do not make browser-local accessors zone-aware.
- [FullCalendar datesSet](https://fullcalendar.io/docs/datesSet): use the requested range and its exclusive end; rendering belongs in content hooks.
- [FullCalendar list view](https://fullcalendar.io/docs/list-view): monthly agenda option.
- [FullCalendar accessibility](https://fullcalendar.io/docs/accessibility): baseline library behavior still requires app-level keyboard checks.
- Modern Web Guidance `spatial-navigation`, consulted in the preceding recommendation: “Limit to composite widgets.” Retain native list/tab behavior outside the calendar rather than adding page-wide arrow handlers.
- Local UI/UX guidance: visible focus, logical keyboard order, touch targets, and responsive layouts. Existing app tokens take precedence over generic generated palette suggestions.
- Local code-security guidance: bound database predicates and escaped event text inform the public-list and rendering checks. No security scan or implementation test was run for this planning-only request.

**Planning self-review:** Scope maps to Tasks 1–6; helper names/types are shared explicitly; API defaults, public visibility, pagination completeness, time boundaries, URL behavior, and UI error states have acceptance cases. Deferred features are listed explicitly. Only this plan file is created by the current request.
