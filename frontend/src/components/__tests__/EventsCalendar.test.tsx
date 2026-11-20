import { forwardRef, useImperativeHandle, useRef, useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import type { EventSummaryView } from '../../types/api';
import type { CalendarFilters, CalendarPeriod } from '../../lib/eventCalendar';
import * as eventCalendarApi from '../../lib/eventCalendarApi';
import { EventsCalendar } from '../events/EventsCalendar';

type MockCalendarViewType = 'dayGridMonth' | 'listMonth';

interface MockDatesSetPayload {
  start: Date;
  end: Date;
  startStr: string;
  endStr: string;
  timeZone: string;
  view: {
    type: MockCalendarViewType;
    title: string;
    currentStart: Date;
    currentEnd: Date;
    activeStart: Date;
    activeEnd: Date;
  };
}

interface MockFullCalendarProps {
  initialView?: MockCalendarViewType;
  initialDate?: string;
  timeZone?: string;
  firstDay?: number;
  dayMaxEvents?: number | boolean;
  moreLinkText?: string | ((num: number) => string);
  moreLinkContent?: (info: { num: number; text: string }) => React.ReactNode;
  events?: Array<{
    id: string;
    title: string;
    start: string;
    end: string;
    allDay: boolean;
    url: string;
  }>;
  eventContent?: (info: {
    event: { id: string; title: string; url: string; startStr: string; endStr: string };
    timeText: string;
    view: { type: MockCalendarViewType };
  }) => React.ReactNode;
  noEventsContent?: (info: { text: string; view: { type: MockCalendarViewType } }) => React.ReactNode;
  datesSet?: (info: MockDatesSetPayload) => void;
  eventClick?: (info: {
    event: { id: string; title: string; url: string };
    jsEvent: MouseEvent;
    el: HTMLElement;
    view: { type: MockCalendarViewType };
  }) => void;
}

function buildMonthBounds(year: number, monthIndexZero: number, viewType: MockCalendarViewType): MockDatesSetPayload {
  const pad = (n: number) => String(n).padStart(2, '0');
  const currentStart = new Date(`${year}-${pad(monthIndexZero + 1)}-01T00:00:00+07:00`);
  const nextYear = monthIndexZero === 11 ? year + 1 : year;
  const nextMonth = (monthIndexZero + 1) % 12;
  const currentEnd = new Date(`${nextYear}-${pad(nextMonth + 1)}-01T00:00:00+07:00`);

  const activeStartStr =
    viewType === 'dayGridMonth'
      ? `${year}-${pad(monthIndexZero + 1)}-01T00:00:00+07:00`
      : `${year}-${pad(monthIndexZero + 1)}-01T00:00:00+07:00`;

  const gridStart = new Date(currentStart);
  if (viewType === 'dayGridMonth') {
    gridStart.setUTCDate(gridStart.getUTCDate() - 5);
  }
  const gridEnd = new Date(currentEnd);
  if (viewType === 'dayGridMonth') {
    gridEnd.setUTCDate(gridEnd.getUTCDate() + 6);
  }

  return {
    start: gridStart,
    end: gridEnd,
    startStr: viewType === 'dayGridMonth' ? gridStart.toISOString() : activeStartStr,
    endStr:
      viewType === 'dayGridMonth'
        ? gridEnd.toISOString()
        : `${nextYear}-${pad(nextMonth + 1)}-01T00:00:00+07:00`,
    timeZone: 'Asia/Ho_Chi_Minh',
    view: {
      type: viewType,
      title: `Tháng ${monthIndexZero + 1} năm ${year}`,
      currentStart,
      currentEnd,
      activeStart: gridStart,
      activeEnd: gridEnd,
    },
  };
}

function parseYearMonth(dateStr: string): { year: number; monthZero: number } {
  const match = /^(\d{4})-(\d{2})/.exec(dateStr);
  if (!match) return { year: 2026, monthZero: 10 };
  return { year: Number(match[1]), monthZero: Number(match[2]) - 1 };
}

vi.mock('@fullcalendar/react/themes/monarch', () => ({ default: { name: 'monarch' } }));
vi.mock('@fullcalendar/react/daygrid', () => ({ default: { name: 'daygrid' } }));
vi.mock('@fullcalendar/react/list', () => ({ default: { name: 'list' } }));
vi.mock('@fullcalendar/react/locales/vi', () => ({ default: { code: 'vi' } }));
vi.mock('@fullcalendar/react/skeleton.css', () => ({}));
vi.mock('@fullcalendar/react/themes/monarch/theme.css', () => ({}));

let lastRenderedFullCalendarProps: MockFullCalendarProps | null = null;
let mockCalendarApiRef: {
  emitDatesSet: (payload: MockDatesSetPayload) => void;
} | null = null;

vi.mock('@fullcalendar/react', () => {
  const MockFullCalendar = forwardRef(function MockFullCalendar(
    props: MockFullCalendarProps,
    ref,
  ) {
    lastRenderedFullCalendarProps = props;
    const initial = parseYearMonth(props.initialDate ?? '2026-11-01');
    const [state, setState] = useState<{
      year: number;
      monthZero: number;
      viewType: MockCalendarViewType;
    }>({
      year: initial.year,
      monthZero: initial.monthZero,
      viewType: props.initialView ?? 'dayGridMonth',
    });

    const stateRef = useRef(state);
    stateRef.current = state;
    const datesSetRef = useRef(props.datesSet);
    datesSetRef.current = props.datesSet;
    const emittedInitialRef = useRef(false);

    if (!emittedInitialRef.current) {
      emittedInitialRef.current = true;
      queueMicrotask(() => {
        datesSetRef.current?.(
          buildMonthBounds(stateRef.current.year, stateRef.current.monthZero, stateRef.current.viewType),
        );
      });
    }

    const emitFor = (year: number, monthZero: number, viewType: MockCalendarViewType) => {
      setState({ year, monthZero, viewType });
      datesSetRef.current?.(buildMonthBounds(year, monthZero, viewType));
    };

    mockCalendarApiRef = {
      emitDatesSet: (payload) => datesSetRef.current?.(payload),
    };

    useImperativeHandle(ref, () => ({
      getApi: () => ({
        view: buildMonthBounds(stateRef.current.year, stateRef.current.monthZero, stateRef.current.viewType).view,
        prev: () => {
          const cur = stateRef.current;
          const nextMonth = cur.monthZero === 0 ? 11 : cur.monthZero - 1;
          const nextYear = cur.monthZero === 0 ? cur.year - 1 : cur.year;
          emitFor(nextYear, nextMonth, cur.viewType);
        },
        next: () => {
          const cur = stateRef.current;
          const nextMonth = cur.monthZero === 11 ? 0 : cur.monthZero + 1;
          const nextYear = cur.monthZero === 11 ? cur.year + 1 : cur.year;
          emitFor(nextYear, nextMonth, cur.viewType);
        },
        today: () => {
          emitFor(2026, 10, stateRef.current.viewType);
        },
        gotoDate: (dateStr: string) => {
          const parsed = parseYearMonth(dateStr);
          emitFor(parsed.year, parsed.monthZero, stateRef.current.viewType);
        },
        changeView: (viewType: MockCalendarViewType) => {
          const cur = stateRef.current;
          emitFor(cur.year, cur.monthZero, viewType);
        },
      }),
    }));

    const events = props.events ?? [];
    const maxVisible =
      typeof props.dayMaxEvents === 'number' ? props.dayMaxEvents : events.length;
    const visibleEvents =
      state.viewType === 'dayGridMonth' ? events.slice(0, maxVisible) : events;
    const hiddenCount =
      state.viewType === 'dayGridMonth' ? Math.max(0, events.length - maxVisible) : 0;

    return (
      <div data-testid="mock-fullcalendar" data-view={state.viewType}>
        {events.length === 0 && props.noEventsContent
          ? props.noEventsContent({
              text: 'Không có sự kiện để hiển thị',
              view: { type: state.viewType },
            })
          : null}
        {visibleEvents.map((ev) => (
          <a
            key={ev.id}
            href={ev.url}
            onClick={(e) => {
              props.eventClick?.({
                event: { id: ev.id, title: ev.title, url: ev.url },
                jsEvent: e.nativeEvent,
                el: e.currentTarget,
                view: { type: state.viewType },
              });
            }}
          >
            {props.eventContent
              ? props.eventContent({
                  event: {
                    id: ev.id,
                    title: ev.title,
                    url: ev.url,
                    startStr: ev.start,
                    endStr: ev.end,
                  },
                  timeText: '09:00',
                  view: { type: state.viewType },
                })
              : ev.title}
          </a>
        ))}
        {hiddenCount > 0 ? (
          <button type="button">
            {props.moreLinkContent
              ? props.moreLinkContent({ num: hiddenCount, text: `+${hiddenCount}` })
              : typeof props.moreLinkText === 'function'
                ? props.moreLinkText(hiddenCount)
                : `+${hiddenCount}`}
          </button>
        ) : null}
        {state.viewType === 'listMonth' && events.length > 0 ? (
          <div data-date="2026-11-20" aria-current="date">
            Hôm nay
          </div>
        ) : null}
      </div>
    );
  });

  return { default: MockFullCalendar };
});

function makeEvent(overrides: Partial<EventSummaryView> = {}): EventSummaryView {
  return {
    id: 'ev-1',
    title: 'Hội thảo Rust Việt Nam',
    status: 'published',
    starts_at: '2026-11-20T02:00:00Z',
    ends_at: '2026-11-20T04:00:00Z',
    timezone: 'Asia/Ho_Chi_Minh',
    location: {
      type: 'in_person',
      venue_name: 'Hội trường A',
      venue_address: 'Đà Nẵng',
      online_url: null,
    },
    capacity: 100,
    registered_count: 25,
    seats_remaining: 75,
    registration_closes_at: null,
    cancellation_deadline: null,
    speaker_application_window: {
      enabled: false,
      closes_at: null,
      is_open: false,
    },
    speaker_materials_closes_at: null,
    max_speakers: null,
    approved_speaker_count: 0,
    published_at: '2026-11-01T00:00:00Z',
    cancelled_at: null,
    cancellation_reason: null,
    created_at: '2026-11-01T00:00:00Z',
    updated_at: '2026-11-01T00:00:00Z',
    ...overrides,
  };
}

function setupMatchMedia(initialMatches = false) {
  let matches = initialMatches;
  const listeners = new Set<(event: MediaQueryListEvent) => void>();
  const addEventListener = vi.fn((_type: string, cb: (event: MediaQueryListEvent) => void) => {
    listeners.add(cb);
  });
  const removeEventListener = vi.fn((_type: string, cb: (event: MediaQueryListEvent) => void) => {
    listeners.delete(cb);
  });
  vi.stubGlobal(
    'matchMedia',
    vi.fn().mockImplementation((query: string) => ({
      matches,
      media: query,
      onchange: null,
      addEventListener,
      removeEventListener,
      addListener: vi.fn(),
      removeListener: vi.fn(),
      dispatchEvent: vi.fn(),
    })),
  );
  return {
    setMatches(next: boolean) {
      matches = next;
      for (const listener of listeners) {
        listener({ matches: next, media: '(max-width: 767px)' } as MediaQueryListEvent);
      }
    },
    addEventListener,
    removeEventListener,
  };
}

const defaultFilters: CalendarFilters = {
  status: 'all',
  locationType: '',
  q: '',
};

function renderCalendar({
  month = '2026-11',
  period = 'all' as CalendarPeriod,
  filters = defaultFilters,
  onMonthChange = vi.fn(),
  onResetFilters = vi.fn(),
} = {}) {
  return render(
    <MemoryRouter initialEntries={['/events?view=calendar&month=2026-11']}>
      <Routes>
        <Route
          path="/events"
          element={
            <EventsCalendar
              month={month}
              period={period}
              filters={filters}
              onMonthChange={onMonthChange}
              onResetFilters={onResetFilters}
            />
          }
        />
        <Route path="/events/:eventId" element={<div data-testid="detail-page">Event detail</div>} />
      </Routes>
    </MemoryRouter>,
  );
}

describe('EventsCalendar', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    lastRenderedFullCalendarProps = null;
    mockCalendarApiRef = null;
    setupMatchMedia(false);
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it('shows loading state while fetching the range, then renders safe literal titles, cancelled precedence, and internal links', async () => {
    let resolveLoad!: (value: EventSummaryView[]) => void;
    const pending = new Promise<EventSummaryView[]>((resolve) => {
      resolveLoad = resolve;
    });
    const fetchSpy = vi
      .spyOn(eventCalendarApi, 'fetchCalendarEvents')
      .mockReturnValueOnce(pending);

    // Freeze the clock before mounting: the calendar captures Date.now() when it mounts,
    // so mocking it afterwards made the test depend on the real date.
    const nowSpy = vi.spyOn(Date, 'now').mockReturnValue(Date.parse('2026-11-20T03:00:00Z'));

    const onMonthChange = vi.fn();
    const { container } = renderCalendar({ onMonthChange });

    await waitFor(() => {
      expect(fetchSpy).toHaveBeenCalledTimes(1);
    });
    expect(screen.getByRole('status')).toHaveTextContent('Đang tải');
    expect(onMonthChange).not.toHaveBeenCalled();

    // Cancelled event during its scheduled interval must display Đã hủy, not Đang diễn ra.
    await act(async () => {
      resolveLoad([
        makeEvent({
          id: 'ev-xss',
          title: '<img src=x onerror=alert(1)> Sự kiện XSS',
          status: 'published',
          starts_at: '2026-11-20T05:00:00Z',
          ends_at: '2026-11-20T07:00:00Z',
        }),
        makeEvent({
          id: 'ev-cancel',
          title: 'Sự kiện bị hủy giữa giờ',
          status: 'cancelled',
          starts_at: '2026-11-20T02:00:00Z',
          ends_at: '2026-11-20T04:00:00Z',
        }),
      ]);
    });

    await waitFor(() => {
      expect(screen.getByText('<img src=x onerror=alert(1)> Sự kiện XSS')).toBeInTheDocument();
    });

    expect(container.querySelector('img')).toBeNull();
    const xssLink = screen.getByRole('link', { name: /<img src=x onerror=alert\(1\)> Sự kiện XSS/i });
    expect(xssLink).toHaveAttribute('href', '/events/ev-xss');
    expect(screen.getByText('Sắp diễn ra')).toBeInTheDocument();
    expect(screen.getByText('Đã hủy')).toBeInTheDocument();
    expect(screen.queryByText('Đang diễn ra')).not.toBeInTheDocument();

    // Verify toolbar accessibility contract: aria-pressed only on persistent view toggles.
    const toolbar = screen.getByRole('toolbar');
    expect(toolbar).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Tháng' })).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByRole('button', { name: 'Danh sách' })).toHaveAttribute('aria-pressed', 'false');
    expect(screen.getByRole('button', { name: 'Hôm nay' })).not.toHaveAttribute('aria-pressed');
    expect(lastRenderedFullCalendarProps?.firstDay).toBe(1);
    expect(lastRenderedFullCalendarProps?.timeZone).toBe('Asia/Ho_Chi_Minh');
    expect(lastRenderedFullCalendarProps?.dayMaxEvents).toBe(3);

    nowSpy.mockRestore();
  });

  it('navigates via SPA on plain click and preserves native behavior on modified click', async () => {
    vi.spyOn(eventCalendarApi, 'fetchCalendarEvents').mockResolvedValueOnce([
      makeEvent({ id: 'ev-nav', title: 'Sự kiện chi tiết' }),
    ]);

    renderCalendar();
    const link = await screen.findByRole('link', { name: /Sự kiện chi tiết/i });

    const modifiedClick = new MouseEvent('click', { bubbles: true, cancelable: true, ctrlKey: true });
    link.dispatchEvent(modifiedClick);
    expect(modifiedClick.defaultPrevented).toBe(false);
    expect(screen.queryByTestId('detail-page')).not.toBeInTheDocument();

    fireEvent.click(link);
    expect(await screen.findByTestId('detail-page')).toBeInTheDocument();
  });

  it('clears old entries immediately on range change, suppresses stale responses, and retries the current range on failure', async () => {
    let resolveNov!: (value: EventSummaryView[]) => void;
    let rejectDec!: (err: Error) => void;
    const novPromise = new Promise<EventSummaryView[]>((resolve) => {
      resolveNov = resolve;
    });
    const decFailPromise = new Promise<EventSummaryView[]>((_resolve, reject) => {
      rejectDec = reject;
    });

    const fetchSpy = vi
      .spyOn(eventCalendarApi, 'fetchCalendarEvents')
      .mockReturnValueOnce(novPromise)
      .mockReturnValueOnce(decFailPromise)
      .mockResolvedValueOnce([makeEvent({ id: 'dec-recovered', title: 'Sự kiện tháng 12' })]);

    const onMonthChange = vi.fn();
    renderCalendar({ onMonthChange });

    await waitFor(() => expect(fetchSpy).toHaveBeenCalledTimes(1));
    const novSignal = fetchSpy.mock.calls[0]?.[2] as AbortSignal;

    // Navigate to next month while November is still slow/pending.
    fireEvent.click(screen.getByRole('button', { name: /Tháng sau/i }));
    expect(onMonthChange).toHaveBeenCalledWith('2026-12');
    expect(novSignal.aborted).toBe(true);

    // Even if November resolves late ignoring AbortSignal, it must NEVER populate December.
    await act(async () => {
      resolveNov([makeEvent({ id: 'nov-stale', title: 'Sự kiện tháng 11 cũ' })]);
    });
    expect(screen.queryByText('Sự kiện tháng 11 cũ')).not.toBeInTheDocument();

    // December fails (e.g. page 2 failure): show alert + Retry, never empty state.
    await act(async () => {
      rejectDec(new Error('Danh sách sự kiện đã thay đổi. Vui lòng tải lại.'));
    });

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Danh sách sự kiện đã thay đổi. Vui lòng tải lại.');
    expect(screen.queryByText('Không có sự kiện trong khoảng ngày này')).not.toBeInTheDocument();

    // Retry reloads the CURRENT range (December), not the old November range.
    const decRange = fetchSpy.mock.calls[1]?.[0];
    fireEvent.click(screen.getByRole('button', { name: 'Thử lại' }));
    await waitFor(() => expect(fetchSpy).toHaveBeenCalledTimes(3));
    expect(fetchSpy.mock.calls[2]?.[0]).toEqual(decRange);
    expect(await screen.findByText('Sự kiện tháng 12')).toBeInTheDocument();
  });

  it('shows empty state with reset-filters and next-month navigation when range has no matching events', async () => {
    vi.spyOn(eventCalendarApi, 'fetchCalendarEvents')
      .mockResolvedValueOnce([])
      .mockResolvedValueOnce([makeEvent({ id: 'dec-1', title: 'Sự kiện tháng sau' })]);

    const onResetFilters = vi.fn();
    const onMonthChange = vi.fn();
    renderCalendar({ onResetFilters, onMonthChange });

    expect(await screen.findByText('Không có sự kiện trong khoảng ngày này')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Đặt lại bộ lọc' }));
    expect(onResetFilters).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole('button', { name: /Xem tháng sau/i }));
    expect(onMonthChange).toHaveBeenCalledWith('2026-12');
    expect(await screen.findByText('Sự kiện tháng sau')).toBeInTheDocument();
  });

  it('suppresses duplicate range fetches and redundant onMonthChange writes when datesSet re-emits the same interval', async () => {
    const fetchSpy = vi
      .spyOn(eventCalendarApi, 'fetchCalendarEvents')
      .mockResolvedValue([]);
    const onMonthChange = vi.fn();
    renderCalendar({ month: '2026-11', onMonthChange });

    await waitFor(() => expect(fetchSpy).toHaveBeenCalledTimes(1));
    const firstRange = fetchSpy.mock.calls[0]?.[0];

    act(() => {
      mockCalendarApiRef?.emitDatesSet({
        start: new Date(firstRange!.from),
        end: new Date(firstRange!.to),
        startStr: firstRange!.from,
        endStr: firstRange!.to,
        timeZone: 'Asia/Ho_Chi_Minh',
        view: {
          type: 'dayGridMonth',
          title: 'Tháng 11 năm 2026',
          currentStart: new Date('2026-10-31T17:00:00Z'), // 2026-11-01 00:00+07:00
          currentEnd: new Date('2026-11-30T17:00:00Z'),
          activeStart: new Date(firstRange!.from),
          activeEnd: new Date(firstRange!.to),
        },
      });
    });

    expect(fetchSpy).toHaveBeenCalledTimes(1);
    expect(onMonthChange).not.toHaveBeenCalled();

    // Crossing UTC month boundary to 2026-11-30T17:00:00Z resolves to Vietnam month 2026-12.
    act(() => {
      mockCalendarApiRef?.emitDatesSet({
        start: new Date('2026-11-30T17:00:00Z'),
        end: new Date('2026-12-31T17:00:00Z'),
        startStr: '2026-11-30T17:00:00Z',
        endStr: '2026-12-31T17:00:00Z',
        timeZone: 'Asia/Ho_Chi_Minh',
        view: {
          type: 'dayGridMonth',
          title: 'Tháng 12 năm 2026',
          currentStart: new Date('2026-11-30T17:00:00Z'),
          currentEnd: new Date('2026-12-31T17:00:00Z'),
          activeStart: new Date('2026-11-30T17:00:00Z'),
          activeEnd: new Date('2026-12-31T17:00:00Z'),
        },
      });
    });

    expect(onMonthChange).toHaveBeenCalledWith('2026-12');
    await waitFor(() => expect(fetchSpy).toHaveBeenCalledTimes(2));
  });

  it('switches to listMonth on narrow screens, restores last desktop view on resize back, and cleans up listeners', async () => {
    const mm = setupMatchMedia(false);
    vi.spyOn(eventCalendarApi, 'fetchCalendarEvents').mockResolvedValue([
      makeEvent({ id: 'ev-r', title: 'Responsive Event' }),
    ]);

    const { unmount } = renderCalendar();
    await screen.findByText('Responsive Event');

    expect(screen.getByTestId('mock-fullcalendar')).toHaveAttribute('data-view', 'dayGridMonth');
    fireEvent.click(screen.getByRole('button', { name: 'Danh sách' }));
    expect(screen.getByTestId('mock-fullcalendar')).toHaveAttribute('data-view', 'listMonth');

    // Shrink below 768px -> forces listMonth and hides desktop subview toggle.
    act(() => {
      mm.setMatches(true);
    });
    expect(screen.getByTestId('mock-fullcalendar')).toHaveAttribute('data-view', 'listMonth');
    expect(screen.queryByRole('button', { name: 'Tháng' })).not.toBeInTheDocument();

    // Return to desktop -> restores last chosen desktop subview (listMonth).
    act(() => {
      mm.setMatches(false);
    });
    expect(screen.getByTestId('mock-fullcalendar')).toHaveAttribute('data-view', 'listMonth');
    expect(screen.getByRole('button', { name: 'Tháng' })).toBeInTheDocument();

    unmount();
    expect(mm.removeEventListener).toHaveBeenCalled();
  });

  it('reclassifies event phases every 60 seconds and on focus without refetching, and cleans up timers', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const startMs = Date.parse('2026-11-20T02:00:00Z');
    const endMs = Date.parse('2026-11-20T04:00:00Z');
    vi.setSystemTime(startMs - 30_000);

    const fetchSpy = vi.spyOn(eventCalendarApi, 'fetchCalendarEvents').mockResolvedValue([
      makeEvent({
        id: 'ev-clock',
        title: 'Sự kiện chuyển trạng thái',
        status: 'published',
        starts_at: new Date(startMs).toISOString(),
        ends_at: new Date(endMs).toISOString(),
      }),
    ]);

    const { unmount } = renderCalendar();
    await screen.findByText('Sự kiện chuyển trạng thái');
    expect(screen.getByText('Sắp diễn ra')).toBeInTheDocument();
    expect(fetchSpy).toHaveBeenCalledTimes(1);

    // Advance 60s across starts_at -> ongoing without refetching.
    await act(async () => {
      vi.advanceTimersByTime(60_000);
    });
    expect(screen.getByText('Đang diễn ra')).toBeInTheDocument();
    expect(fetchSpy).toHaveBeenCalledTimes(1);

    // Move past ends_at and fire window focus -> past without refetching.
    vi.setSystemTime(endMs + 1000);
    act(() => {
      window.dispatchEvent(new Event('focus'));
    });
    expect(screen.getByText('Đã diễn ra')).toBeInTheDocument();
    expect(fetchSpy).toHaveBeenCalledTimes(1);

    const clearIntervalSpy = vi.spyOn(window, 'clearInterval');
    unmount();
    expect(clearIntervalSpy).toHaveBeenCalled();
  });

  it('caps visible day events with +N sự kiện disclosure, syncs external month changes, and scrolls agenda to today', async () => {
    const denseEvents = Array.from({ length: 5 }, (_, idx) =>
      makeEvent({ id: `ev-${idx + 1}`, title: `Sự kiện dày ${idx + 1}` }),
    );
    const fetchSpy = vi
      .spyOn(eventCalendarApi, 'fetchCalendarEvents')
      .mockResolvedValue(denseEvents);

    const onMonthChange = vi.fn();
    const { rerender } = render(
      <MemoryRouter initialEntries={['/events?view=calendar&month=2026-11']}>
        <Routes>
          <Route
            path="/events"
            element={
              <EventsCalendar
                month="2026-11"
                period="all"
                filters={defaultFilters}
                onMonthChange={onMonthChange}
              />
            }
          />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('+2 sự kiện')).toBeInTheDocument();
    expect(screen.getByText('Sự kiện dày 1')).toBeInTheDocument();
    expect(screen.getByText('Sự kiện dày 3')).toBeInTheDocument();
    expect(screen.queryByText('Sự kiện dày 4')).not.toBeInTheDocument();

    // External month change (e.g. Back/Forward) drives gotoDate without feedback loop.
    rerender(
      <MemoryRouter initialEntries={['/events?view=calendar&month=2026-12']}>
        <Routes>
          <Route
            path="/events"
            element={
              <EventsCalendar
                month="2026-12"
                period="all"
                filters={defaultFilters}
                onMonthChange={onMonthChange}
              />
            }
          />
        </Routes>
      </MemoryRouter>,
    );

    await waitFor(() => expect(fetchSpy).toHaveBeenCalledTimes(2));
    expect(screen.getByRole('heading', { level: 2 })).toHaveTextContent('Tháng 12, 2026');
    expect(onMonthChange).not.toHaveBeenCalled();

    // Clicking Hôm nay in dayGridMonth does NOT defer an agenda scroll into a subsequent listMonth switch.
    const scrollIntoViewMock = vi.fn();
    Object.defineProperty(HTMLElement.prototype, 'scrollIntoView', {
      configurable: true,
      writable: true,
      value: scrollIntoViewMock,
    });

    try {
      fireEvent.click(screen.getByRole('button', { name: 'Hôm nay' }));
      await waitFor(() => expect(fetchSpy).toHaveBeenCalledTimes(3));
      expect(scrollIntoViewMock).not.toHaveBeenCalled();

      // Switch to agenda listMonth: still no scroll until Hôm nay is clicked in agenda.
      fireEvent.click(screen.getByRole('button', { name: 'Danh sách' }));
      await waitFor(() => expect(fetchSpy).toHaveBeenCalledTimes(4));
      expect(scrollIntoViewMock).not.toHaveBeenCalled();

      fireEvent.click(screen.getByRole('button', { name: 'Hôm nay' }));
      await waitFor(() => expect(scrollIntoViewMock).toHaveBeenCalledTimes(1));
      expect(scrollIntoViewMock.mock.instances[0]).toBe(
        document.querySelector('[aria-current="date"]'),
      );
    } finally {
      delete (HTMLElement.prototype as { scrollIntoView?: unknown }).scrollIntoView;
    }
  });
});
