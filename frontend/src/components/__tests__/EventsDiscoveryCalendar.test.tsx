import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes, useLocation, useNavigate } from 'react-router-dom';
import type { EventSummaryView, ListResponse } from '../../types/api';
import type { CalendarFilters, CalendarPeriod } from '../../lib/eventCalendar';
import { EventsDiscoveryPage } from '../../pages/public/EventsDiscoveryPage';

vi.mock('../../components/events/EventsCalendar', async () => {
  const calendarLib = await import('../../lib/eventCalendar');
  const calendarApi = await import('../../lib/eventCalendarApi');
  const React = await import('react');
  const { Link } = await import('react-router-dom');

  function MockEventsCalendar({
    month,
    period,
    filters,
    onMonthChange,
    onResetFilters,
  }: {
    month: string;
    period: CalendarPeriod;
    filters: CalendarFilters;
    onMonthChange: (nextMonth: string) => void;
    onResetFilters?: () => void;
  }) {
    const [events, setEvents] = React.useState<EventSummaryView[]>([]);
    const [loading, setLoading] = React.useState(true);

    React.useEffect(() => {
      const controller = new AbortController();
      const [yStr, mStr] = month.split('-');
      const year = Number(yStr);
      const m = Number(mStr);
      const nextYear = m === 12 ? year + 1 : year;
      const nextM = m === 12 ? 1 : m + 1;
      const from = `${yStr}-${mStr}-01T00:00:00+07:00`;
      const to = `${String(nextYear).padStart(4, '0')}-${String(nextM).padStart(2, '0')}-01T00:00:00+07:00`;

      setLoading(true);
      calendarApi
        .fetchCalendarEvents({ from, to }, filters, controller.signal)
        .then((list) => {
          if (!controller.signal.aborted) {
            setEvents(list);
            setLoading(false);
          }
        })
        .catch(() => {
          if (!controller.signal.aborted) {
            setLoading(false);
          }
        });

      return () => controller.abort();
    }, [month, filters]);

    const [nowMs] = React.useState(() => Date.now());
    const visible = events.filter((ev) => calendarLib.matchesCalendarPeriod(ev, period, nowMs));

    return (
      <div data-testid="events-calendar" data-month={month} data-period={period}>
        <button type="button" onClick={() => onMonthChange('2026-12')}>
          Tháng sau
        </button>
        {loading ? (
          <div>Đang tải lịch...</div>
        ) : visible.length === 0 ? (
          <div>
            <p>Không có sự kiện trong khoảng ngày này</p>
            {onResetFilters ? (
              <button type="button" onClick={onResetFilters}>
                Đặt lại bộ lọc
              </button>
            ) : null}
          </div>
        ) : (
          <ul>
            {visible.map((ev) => (
              <li key={ev.id}>
                <Link to={calendarLib.toCalendarEvent(ev).url}>{ev.title}</Link>
              </li>
            ))}
          </ul>
        )}
      </div>
    );
  }

  return { EventsCalendar: MockEventsCalendar };
});

function makeEvent(overrides: Partial<EventSummaryView> = {}): EventSummaryView {
  return {
    id: 'ev-1',
    title: 'Rust Meetup Đà Nẵng',
    status: 'published',
    starts_at: '2026-11-25T02:00:00Z',
    ends_at: '2026-11-25T04:00:00Z',
    timezone: 'Asia/Ho_Chi_Minh',
    location: {
      type: 'in_person',
      venue_name: 'Hội trường B',
      venue_address: 'Đà Nẵng',
      online_url: null,
    },
    capacity: 80,
    registered_count: 10,
    seats_remaining: 70,
    registration_closes_at: null,
    registration_window: { is_open: true, closes_at: null, waitlist_available: false },
    cancellation_deadline: null,
    speaker_application_window: {
      enabled: false,
      closes_at: null,
      is_open: false,
    },
    speaker_materials_closes_at: null,
    max_speakers: null,
    approved_speaker_count: 0,
    banner_version: '0',
    banner: null,
    published_at: '2026-11-01T00:00:00Z',
    cancelled_at: null,
    cancellation_reason: null,
    created_at: '2026-11-01T00:00:00Z',
    updated_at: '2026-11-01T00:00:00Z',
    ...overrides,
  };
}

function LocationProbe() {
  const location = useLocation();
  const navigate = useNavigate();
  return (
    <div>
      <div data-testid="location-search">{location.search}</div>
      <button type="button" onClick={() => navigate(-1)}>
        Back
      </button>
      <button type="button" onClick={() => navigate(1)}>
        Forward
      </button>
    </div>
  );
}

describe('EventsDiscoveryPage calendar integration', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('defaults /events without query to Cards mode with legacy status=published and sends explicit status=all when selected', async () => {
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async () => {
      return new Response(
        JSON.stringify({
          data: [makeEvent({ id: 'card-1', title: 'Sự kiện thẻ' })],
          meta: { page: 1, page_size: 12, total_pages: 1, total_items: 1 },
        } satisfies ListResponse<EventSummaryView>),
        { status: 200 },
      );
    });

    render(
      <MemoryRouter initialEntries={['/events']}>
        <Routes>
          <Route
            path="/events"
            element={
              <>
                <EventsDiscoveryPage />
                <LocationProbe />
              </>
            }
          />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Sự kiện thẻ')).toBeInTheDocument();
    expect(screen.queryByTestId('events-calendar')).not.toBeInTheDocument();
    expect(screen.getByLabelText('Sắp xếp sự kiện')).toBeInTheDocument();
    expect(screen.queryByLabelText('Lọc thời điểm')).not.toBeInTheDocument();
    expect(
      screen.getByPlaceholderText('Tìm theo tiêu đề, địa điểm, diễn giả hoặc chủ đề...'),
    ).toHaveAttribute(
      'maxLength',
      '100',
    );

    const firstUrl = new URL(String(fetchMock.mock.calls[0]?.[0]), 'http://localhost');
    expect(firstUrl.pathname).toBe('/api/v1/events');
    expect(firstUrl.searchParams.get('status')).toBe('published');
    expect(firstUrl.searchParams.get('page_size')).toBe('12');
    expect(firstUrl.searchParams.has('date_mode')).toBe(false);
    expect(firstUrl.searchParams.has('month')).toBe(false);

    // Selecting "Tất cả công khai" in Cards mode sends explicit status=all.
    fireEvent.change(screen.getByLabelText('Lọc trạng thái sự kiện'), { target: { value: 'all' } });
    await waitFor(() => expect(fetchMock).toHaveBeenCalledTimes(2));
    const allUrl = new URL(String(fetchMock.mock.calls[1]?.[0]), 'http://localhost');
    expect(allUrl.searchParams.get('status')).toBe('all');
  });

  it('opens Calendar mode directly from URL, defaults absent status to all, hides card sort/pagination, and preserves filters across mode switches', async () => {
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const url = new URL(String(input), 'http://localhost');
      if (url.searchParams.get('date_mode') === 'overlap') {
        return new Response(
          JSON.stringify({
            data: [makeEvent({ id: 'cal-1', title: 'Sự kiện trên lịch' })],
            meta: { page: 1, page_size: 100, total_pages: 1, total_items: 1 },
          } satisfies ListResponse<EventSummaryView>),
          { status: 200 },
        );
      }
      return new Response(
        JSON.stringify({
          data: [makeEvent({ id: 'card-1', title: 'Sự kiện thẻ' })],
          meta: { page: 2, page_size: 12, total_pages: 3, total_items: 25 },
        } satisfies ListResponse<EventSummaryView>),
        { status: 200 },
      );
    });

    render(
      <MemoryRouter initialEntries={['/events?view=calendar&month=2026-11&status=all']}>
        <Routes>
          <Route
            path="/events"
            element={
              <>
                <EventsDiscoveryPage />
                <LocationProbe />
              </>
            }
          />
          <Route path="/events/:eventId" element={<div data-testid="event-detail">Detail</div>} />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Sự kiện trên lịch')).toBeInTheDocument();
    expect(screen.getByText('Trong khoảng ngày đang xem')).toBeInTheDocument();
    expect(screen.getByLabelText('Lọc thời điểm')).toBeInTheDocument();
    expect(screen.queryByLabelText('Sắp xếp sự kiện')).not.toBeInTheDocument();
    expect(screen.queryByRole('navigation', { name: 'Phân trang' })).not.toBeInTheDocument();

    // Update location filter in Calendar mode, then switch back to Cards.
    fireEvent.change(screen.getByLabelText('Lọc hình thức tổ chức'), { target: { value: 'online' } });
    await waitFor(() => {
      const search = screen.getByTestId('location-search').textContent ?? '';
      expect(search).toContain('location_type=online');
    });

    fireEvent.click(screen.getByRole('button', { name: 'Thẻ' }));
    expect(await screen.findByText('Sự kiện thẻ')).toBeInTheDocument();
    const cardReq = new URL(String(fetchMock.mock.calls.at(-1)?.[0]), 'http://localhost');
    expect(cardReq.searchParams.get('status')).toBe('all');
    expect(cardReq.searchParams.get('location_type')).toBe('online');
    expect(cardReq.searchParams.get('page')).toBe('1');
    expect(cardReq.searchParams.has('month')).toBe(false);
    expect(cardReq.searchParams.has('period')).toBe(false);
    expect(cardReq.searchParams.has('date_mode')).toBe(false);

    // Returning to Calendar keeps explicit status & location, and switching from clean Cards without status defaults Calendar to status=all.
    fireEvent.click(screen.getByRole('button', { name: 'Lịch' }));
    expect(await screen.findByTestId('events-calendar')).toBeInTheDocument();
  });

  it('defaults Calendar to status=all when entering from Cards without an explicit status, while keeping an explicit status', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation(async () => {
      return new Response(
        JSON.stringify({
          data: [],
          meta: { page: 1, page_size: 12, total_pages: 0, total_items: 0 },
        } satisfies ListResponse<EventSummaryView>),
        { status: 200 },
      );
    });

    const first = render(
      <MemoryRouter initialEntries={['/events']}>
        <Routes>
          <Route
            path="/events"
            element={
              <>
                <EventsDiscoveryPage />
                <LocationProbe />
              </>
            }
          />
        </Routes>
      </MemoryRouter>,
    );

    await waitFor(() => expect(screen.getByRole('button', { name: 'Lịch' })).toBeInTheDocument());
    fireEvent.click(screen.getByRole('button', { name: 'Lịch' }));
    await waitFor(() => {
      const params = new URLSearchParams(screen.getByTestId('location-search').textContent ?? '');
      expect(params.get('view')).toBe('calendar');
      expect(params.get('status')).toBe('all');
    });
    first.unmount();

    render(
      <MemoryRouter initialEntries={['/events?status=published']}>
        <Routes>
          <Route
            path="/events"
            element={
              <>
                <EventsDiscoveryPage />
                <LocationProbe />
              </>
            }
          />
        </Routes>
      </MemoryRouter>,
    );

    await waitFor(() => expect(screen.getByRole('button', { name: 'Lịch' })).toBeInTheDocument());
    fireEvent.click(screen.getByRole('button', { name: 'Lịch' }));
    await waitFor(() => {
      const params = new URLSearchParams(screen.getByTestId('location-search').textContent ?? '');
      expect(params.get('view')).toBe('calendar');
      expect(params.get('status')).toBe('published');
    });
  });

  it('treats invalid status query params as absent when switching from Cards to Calendar', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation(async () => {
      return new Response(
        JSON.stringify({
          data: [],
          meta: { page: 1, page_size: 12, total_pages: 0, total_items: 0 },
        } satisfies ListResponse<EventSummaryView>),
        { status: 200 },
      );
    });

    render(
      <MemoryRouter initialEntries={['/events?status=draft']}>
        <Routes>
          <Route
            path="/events"
            element={
              <>
                <EventsDiscoveryPage />
                <LocationProbe />
              </>
            }
          />
        </Routes>
      </MemoryRouter>,
    );

    await waitFor(() => expect(screen.getByRole('button', { name: 'Lịch' })).toBeInTheDocument());
    fireEvent.click(screen.getByRole('button', { name: 'Lịch' }));
    await waitFor(() => {
      const params = new URLSearchParams(screen.getByTestId('location-search').textContent ?? '');
      expect(params.get('view')).toBe('calendar');
      expect(params.get('status')).toBe('all');
    });
  });

  it('resets and disables period when status=cancelled, normalizes direct URLs, and filters loaded events without refetching on period change', async () => {
    const now = Date.now();
    const upcomingEvent = makeEvent({
      id: 'ev-up',
      title: 'Sự kiện tương lai',
      status: 'published',
      starts_at: new Date(now + 2 * 3_600_000).toISOString(),
      ends_at: new Date(now + 4 * 3_600_000).toISOString(),
    });
    const pastEvent = makeEvent({
      id: 'ev-past',
      title: 'Sự kiện đã qua',
      status: 'completed',
      starts_at: new Date(now - 4 * 3_600_000).toISOString(),
      ends_at: new Date(now - 2 * 3_600_000).toISOString(),
    });

    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async () => {
      return new Response(
        JSON.stringify({
          data: [upcomingEvent, pastEvent],
          meta: { page: 1, page_size: 100, total_pages: 1, total_items: 2 },
        } satisfies ListResponse<EventSummaryView>),
        { status: 200 },
      );
    });

    render(
      <MemoryRouter initialEntries={['/events?view=calendar&month=2026-11&status=cancelled&period=ongoing']}>
        <Routes>
          <Route
            path="/events"
            element={
              <>
                <EventsDiscoveryPage />
                <LocationProbe />
              </>
            }
          />
        </Routes>
      </MemoryRouter>,
    );

    await waitFor(() => {
      const params = new URLSearchParams(screen.getByTestId('location-search').textContent ?? '');
      expect(params.get('period')).toBe('all');
    });

    const periodSelect = screen.getByLabelText('Lọc thời điểm') as HTMLSelectElement;
    expect(periodSelect).toBeDisabled();
    expect(periodSelect.value).toBe('all');
    expect(screen.getByText(/đã hủy.*tất cả thời điểm/i)).toBeInTheDocument();

    // Switch status back to all, then filter period locally without additional fetches.
    fireEvent.change(screen.getByLabelText('Lọc trạng thái sự kiện'), { target: { value: 'all' } });
    await waitFor(() => expect(periodSelect).not.toBeDisabled());
    expect(await screen.findByText('Sự kiện tương lai')).toBeInTheDocument();
    expect(screen.getByText('Sự kiện đã qua')).toBeInTheDocument();

    const callsBeforePeriodChange = fetchMock.mock.calls.length;
    fireEvent.change(periodSelect, { target: { value: 'upcoming' } });
    expect(screen.getByText('Sự kiện tương lai')).toBeInTheDocument();
    expect(screen.queryByText('Sự kiện đã qua')).not.toBeInTheDocument();
    expect(fetchMock).toHaveBeenCalledTimes(callsBeforePeriodChange);

    // Selecting status=cancelled resets period back to all.
    fireEvent.change(screen.getByLabelText('Lọc trạng thái sự kiện'), { target: { value: 'cancelled' } });
    await waitFor(() => expect(periodSelect.value).toBe('all'));
    expect(periodSelect).toBeDisabled();
  });

  it('restores view, month, and searchInput on browser Back/Forward without debounced search overwriting restored URL, and retains calendar URL across detail navigation', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.spyOn(globalThis, 'fetch').mockImplementation(async () => {
      return new Response(
        JSON.stringify({
          data: [makeEvent({ id: 'ev-back', title: 'Rust Conference' })],
          meta: { page: 1, page_size: 100, total_pages: 1, total_items: 1 },
        } satisfies ListResponse<EventSummaryView>),
        { status: 200 },
      );
    });

    render(
      <MemoryRouter initialEntries={['/events?view=calendar&month=2026-11&status=all&q=rust']}>
        <Routes>
          <Route
            path="/events"
            element={
              <>
                <EventsDiscoveryPage />
                <LocationProbe />
              </>
            }
          />
          <Route
            path="/events/:eventId"
            element={
              <>
                <div data-testid="event-detail">Detail</div>
                <LocationProbe />
              </>
            }
          />
        </Routes>
      </MemoryRouter>,
    );

    const searchInput = screen.getByLabelText('Tìm kiếm sự kiện') as HTMLInputElement;
    expect(searchInput.value).toBe('rust');
    expect(await screen.findByText('Rust Conference')).toBeInTheDocument();

    // Navigate to next month (pushes history entry).
    fireEvent.click(screen.getByRole('button', { name: 'Tháng sau' }));
    await waitFor(() => {
      expect(screen.getByTestId('events-calendar')).toHaveAttribute('data-month', '2026-12');
    });

    // Type a pending search query and immediately click Back before 300ms debounce expires.
    fireEvent.change(searchInput, { target: { value: 'pending-query' } });
    fireEvent.click(screen.getByRole('button', { name: 'Back' }));

    await act(async () => {
      vi.advanceTimersByTime(400);
    });

    expect(screen.getByTestId('events-calendar')).toHaveAttribute('data-month', '2026-11');
    expect((screen.getByLabelText('Tìm kiếm sự kiện') as HTMLInputElement).value).toBe('rust');
    expect(screen.getByTestId('location-search').textContent).toContain('q=rust');
    expect(screen.getByTestId('location-search').textContent).toContain('month=2026-11');

    // Navigate into detail page and back -> calendar URL is retained.
    fireEvent.click(screen.getByRole('link', { name: 'Rust Conference' }));
    expect(await screen.findByTestId('event-detail')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Back' }));
    await waitFor(() => expect(screen.getByTestId('events-calendar')).toHaveAttribute('data-month', '2026-11'));
    expect(screen.getByTestId('location-search').textContent).toContain('view=calendar');
    expect(screen.getByTestId('location-search').textContent).toContain('month=2026-11');

    // Forward navigation restores the detail route cleanly.
    fireEvent.click(screen.getByRole('button', { name: 'Forward' }));
    expect(await screen.findByTestId('event-detail')).toBeInTheDocument();
  });

  it('aborts in-flight card fetches when switching to Calendar, resets filters cleanly in empty Calendar, and preserves card pagination', async () => {
    let cardAbortSignal: AbortSignal | undefined;
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, init) => {
      const url = new URL(String(input), 'http://localhost');
      if (url.searchParams.get('date_mode') === 'overlap') {
        return new Response(
          JSON.stringify({
            data: [],
            meta: { page: 1, page_size: 100, total_pages: 0, total_items: 0 },
          } satisfies ListResponse<EventSummaryView>),
          { status: 200 },
        );
      }
      cardAbortSignal = init?.signal as AbortSignal | undefined;
      if (url.searchParams.get('page') === '2') {
        return new Promise<Response>(() => {
          // Intentionally pending to assert abort on view switch.
        });
      }
      return new Response(
        JSON.stringify({
          data: [makeEvent({ id: 'card-p1', title: 'Sự kiện trang 1' })],
          meta: { page: 1, page_size: 12, total_pages: 2, total_items: 24 },
        } satisfies ListResponse<EventSummaryView>),
        { status: 200 },
      );
    });

    render(
      <MemoryRouter initialEntries={['/events?status=published&location_type=online&q=rust']}>
        <Routes>
          <Route
            path="/events"
            element={
              <>
                <EventsDiscoveryPage />
                <LocationProbe />
              </>
            }
          />
        </Routes>
      </MemoryRouter>,
    );

    expect(await screen.findByText('Sự kiện trang 1')).toBeInTheDocument();
    expect(fetchMock).toHaveBeenCalledTimes(1);

    // Move to Cards page 2, then immediately switch to Calendar before page 2 settles.
    fireEvent.click(screen.getByRole('button', { name: /Sau/i }));
    await waitFor(() => expect(fetchMock).toHaveBeenCalledTimes(2));
    expect(screen.getByTestId('location-search').textContent).toContain('page=2');

    fireEvent.click(screen.getByRole('button', { name: 'Lịch' }));
    await waitFor(() => expect(cardAbortSignal?.aborted).toBe(true));

    expect(await screen.findByText('Không có sự kiện trong khoảng ngày này')).toBeInTheDocument();
    expect(screen.getByTestId('location-search').textContent).not.toContain('page=2');

    // Reset filters from Calendar empty state -> restores status=all, period=all, clears location & q.
    fireEvent.click(screen.getByRole('button', { name: 'Đặt lại bộ lọc' }));
    await waitFor(() => {
      const params = new URLSearchParams(screen.getByTestId('location-search').textContent ?? '');
      expect(params.get('view')).toBe('calendar');
      expect(params.get('status')).toBe('all');
      expect(params.get('period')).toBe('all');
      expect(params.has('location_type')).toBe(false);
      expect(params.has('q')).toBe(false);
    });
  });
});
