import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes, useLocation, useNavigate } from 'react-router-dom';
import type { EventSummaryView, ListResponse } from '../../types/api';
import { EventsDiscoveryPage } from '../../pages/public/EventsDiscoveryPage';
import { useEventStream } from '../../hooks/useEventStream';

vi.mock('../../hooks/useEventStream', () => ({
  useEventStream: vi.fn(),
  useEventStreamSubscriptions: vi.fn(),
}));

vi.mock('../../components/events/EventsCalendar', () => ({
  EventsCalendar: ({ cfpOnly, period, month, filters, onMonthChange }: {
    cfpOnly?: boolean;
    period: string;
    month: string;
    filters: { locationType: string; q: string };
    onMonthChange: (month: string) => void;
  }) => (
    <div data-testid="events-calendar" data-cfp-only={String(Boolean(cfpOnly))} data-period={period} data-month={month} data-format={filters.locationType} data-search={filters.q}>
      <button onClick={() => onMonthChange('2027-01')}>Next month</button>
    </div>
  ),
}));

function makeEvent(overrides: Partial<EventSummaryView> = {}): EventSummaryView {
  return {
    id: 'event-1', title: 'Cloud Day Đà Nẵng', status: 'published',
    starts_at: '2026-12-20T02:00:00Z', ends_at: '2026-12-20T04:00:00Z', timezone: 'Asia/Ho_Chi_Minh',
    location: { type: 'in_person', venue_name: 'Hội trường A', venue_address: 'Đà Nẵng', online_url: null },
    capacity: 100, registered_count: 60, seats_remaining: 40, registration_opens_at: null, registration_closes_at: null,
    registration_window: { opens_at: null, closes_at: null, is_open: true },
    speaker_application_window: { enabled: false, closes_at: null, is_open: false },
    speaker_materials_closes_at: null, max_speakers: null, approved_speaker_count: 0,
    banner_version: '0', banner: null,
    published_at: '2026-11-01T00:00:00Z', cancelled_at: null, cancellation_reason: null,
    has_recap: false, has_recording: false,
    series: null, topic_tags: [],
    created_at: '2026-11-01T00:00:00Z', updated_at: '2026-11-01T00:00:00Z',
    ...overrides,
  };
}

function response(events: EventSummaryView[], page = 1, totalPages = 1): Response {
  return new Response(JSON.stringify({
    data: events,
    meta: { page, page_size: 100, total_pages: totalPages, total_items: events.length * totalPages },
  } satisfies ListResponse<EventSummaryView>), { status: 200 });
}

function LocationProbe() {
  const location = useLocation();
  const navigate = useNavigate();
  return <><output data-testid="location">{location.search}</output><button onClick={() => navigate(-1)}>Back</button><button onClick={() => navigate(1)}>Forward</button></>;
}

afterEach(() => vi.restoreAllMocks());

describe('EventsDiscoveryPage', () => {
  it('loads all events newest first, filters client-side and stores filters in the URL', async () => {
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockResolvedValue(response([
      makeEvent(),
      makeEvent({ id: 'online', title: 'Serverless Online', location: { type: 'online', venue_name: null, venue_address: null, online_url: null }, seats_remaining: 0, registration_window: { opens_at: null, closes_at: null, is_open: false } }),
    ]));
    render(<MemoryRouter initialEntries={['/events']}><Routes><Route path="/events" element={<><EventsDiscoveryPage /><LocationProbe /></>} /></Routes></MemoryRouter>);
    expect(await screen.findByText('Cloud Day Đà Nẵng')).toBeInTheDocument();
    const url = new URL(String(fetchMock.mock.calls[0]?.[0]), 'http://localhost');
    expect(url.searchParams.get('status')).toBe('all');
    expect(url.searchParams.get('sort')).toBe('-starts_at');
    expect(screen.getByRole('combobox', { name: 'Month' })).toHaveValue('');
    expect(screen.queryByRole('option', { name: 'Upcoming' })).not.toBeInTheDocument();
    expect(url.searchParams.get('page_size')).toBe('100');

    fireEvent.change(screen.getByPlaceholderText('Search by name or location…'), { target: { value: 'serverless' } });
    expect(screen.getByTestId('location')).toHaveTextContent('q=serverless');
    expect(screen.getByText('Serverless Online')).toBeInTheDocument();
    fireEvent.change(screen.getByRole('combobox', { name: 'Format' }), { target: { value: 'online' } });
    expect(screen.getByTestId('location')).toHaveTextContent('location_type=online');
    fireEvent.click(screen.getByRole('checkbox', { name: 'Spots available' }));
    expect(screen.getByTestId('location')).toHaveTextContent('available=1');
    expect(screen.getByText('No matching events')).toBeInTheDocument();
    // Format and availability are filtered on the loaded rows; only `q` goes to the API.
    await waitFor(() => expect(fetchMock).toHaveBeenCalledTimes(2));
    const searched = new URL(String(fetchMock.mock.calls[1]?.[0]), 'http://localhost');
    expect(searched.searchParams.get('q')).toBe('serverless');
  });

  it('maps legacy CFP links to the checkbox and past/cancelled links to All events', async () => {
    const cancelled = makeEvent({ id: 'cancelled', title: 'Sự kiện đã hủy', status: 'cancelled' });
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async () => response([cancelled]));
    const view = render(<MemoryRouter initialEntries={['/events?tab=cfp']}><Routes><Route path="/events" element={<EventsDiscoveryPage />} /></Routes></MemoryRouter>);
    await waitFor(() => expect(fetchMock).toHaveBeenCalledTimes(1));
    expect(new URL(String(fetchMock.mock.calls[0]?.[0]), 'http://localhost').searchParams.get('status')).toBe('all');
    expect(screen.getByRole('checkbox', { name: 'CFP open' })).toHaveAttribute('data-state', 'checked');
    view.unmount();

    render(<MemoryRouter initialEntries={['/events?status=cancelled']}><Routes><Route path="/events" element={<EventsDiscoveryPage />} /></Routes></MemoryRouter>);
    expect(await screen.findByText('Sự kiện đã hủy')).toBeInTheDocument();
    expect(screen.getByRole('combobox', { name: 'Month' })).toHaveValue('');
    expect(new URL(String(fetchMock.mock.calls[1]?.[0]), 'http://localhost').searchParams.get('status')).toBe('all');
  });

  it('lists past events newest first even when the response is unsorted', async () => {
    const older = makeEvent({
      id: 'past-older',
      title: 'Sự kiện cũ hơn',
      status: 'completed',
      starts_at: '2020-01-10T02:00:00Z',
      ends_at: '2020-01-10T04:00:00Z',
    });
    const newer = makeEvent({
      id: 'past-newer',
      title: 'Sự kiện mới hơn',
      status: 'completed',
      starts_at: '2020-03-10T02:00:00Z',
      ends_at: '2020-03-10T04:00:00Z',
    });
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockResolvedValue(response([older, newer]));

    render(<MemoryRouter initialEntries={['/events?tab=past']}><Routes><Route path="/events" element={<EventsDiscoveryPage />} /></Routes></MemoryRouter>);

    expect(await screen.findByText('Sự kiện mới hơn')).toBeInTheDocument();
    expect(screen.getAllByRole('heading', { level: 3 }).map((heading) => heading.textContent)).toEqual([
      'Sự kiện mới hơn',
      'Sự kiện cũ hơn',
    ]);
    expect(new URL(String(fetchMock.mock.calls[0]?.[0]), 'http://localhost').searchParams.get('sort')).toBe('-starts_at');
  });

  it('filters by month and lists that month newest first', async () => {
    const december = makeEvent({ id: 'dec', title: 'December meetup', starts_at: '2026-12-05T02:00:00Z', ends_at: '2026-12-05T04:00:00Z' });
    const january = makeEvent({ id: 'jan', title: 'January meetup', starts_at: '2027-01-09T02:00:00Z', ends_at: '2027-01-09T04:00:00Z' });
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async () => response([january, december]));
    render(<MemoryRouter initialEntries={['/events?month=2026-12']}><Routes><Route path="/events" element={<><EventsDiscoveryPage /><LocationProbe /></>} /></Routes></MemoryRouter>);
    expect(await screen.findByText('December meetup')).toBeInTheDocument();
    expect(screen.queryByText('January meetup')).not.toBeInTheDocument();
    expect(screen.getByRole('combobox', { name: 'Month' })).toHaveValue('2026-12');
    expect(within(screen.getByRole('combobox', { name: 'Month' })).getByRole('option', { name: 'December 2026' })).toBeInTheDocument();
    expect(new URL(String(fetchMock.mock.calls[0]?.[0]), 'http://localhost').searchParams.get('status')).toBe('all');
    fireEvent.change(screen.getByRole('combobox', { name: 'Month' }), { target: { value: '' } });
    expect(screen.getByTestId('location')).not.toHaveTextContent('month=');
  });

  it('restores search and filters from a deep link and browser history', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation(async () => response([makeEvent()]));
    render(<MemoryRouter initialEntries={['/events', '/events?tab=cfp&q=cloud&location_type=in_person&available=1']} initialIndex={1}><Routes><Route path="/events" element={<><EventsDiscoveryPage /><LocationProbe /></>} /></Routes></MemoryRouter>);
    expect(await screen.findByDisplayValue('cloud')).toBeInTheDocument();
    expect(screen.getByRole('checkbox', { name: 'CFP open' })).toHaveAttribute('data-state', 'checked');
    expect(screen.getByRole('combobox', { name: 'Format' })).toHaveValue('in_person');
    expect(screen.getByRole('checkbox', { name: 'Spots available' })).toHaveAttribute('data-state', 'checked');
    fireEvent.click(screen.getByText('Back'));
    await waitFor(() => expect(screen.getByPlaceholderText('Search by name or location…')).toHaveValue(''));
    fireEvent.click(screen.getByText('Forward'));
    await waitFor(() => expect(screen.getByPlaceholderText('Search by name or location…')).toHaveValue('cloud'));
  });

  it('fetches pages one after another on a page deep link and load-more fetches only the next page', async () => {
    const requested: number[] = [];
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const requestedPage = Number(new URL(String(input), 'http://localhost').searchParams.get('page'));
      requested.push(requestedPage);
      return response([makeEvent({ id: `event-${requestedPage}`, title: `Sự kiện trang ${requestedPage}` })], requestedPage, 3);
    });
    render(<MemoryRouter initialEntries={['/events?page=2']}><Routes><Route path="/events" element={<><EventsDiscoveryPage /><LocationProbe /></>} /></Routes></MemoryRouter>);
    expect(await screen.findByText('Sự kiện trang 2')).toBeInTheDocument();
    expect(screen.getByText('Sự kiện trang 1')).toBeInTheDocument();
    expect(requested).toEqual([1, 2]);
    fireEvent.click(screen.getByRole('button', { name: 'Load more events' }));
    expect(screen.getByTestId('location')).toHaveTextContent('page=3');
    expect(await screen.findByText('Sự kiện trang 3')).toBeInTheDocument();
    expect(screen.getByText('Sự kiện trang 1')).toBeInTheDocument();
    // BUG-05: load more appends one page instead of refetching pages 1..n.
    expect(requested).toEqual([1, 2, 3]);
    expect(fetchMock).toHaveBeenCalledTimes(3);
    expect(screen.queryByRole('button', { name: 'Load more events' })).not.toBeInTheDocument();
  });

  it('keeps the next page when a stream refresh overlaps Load more', async () => {
    let finishRefresh!: (response: Response) => void;
    const pending = new Promise<Response>((resolve) => { finishRefresh = resolve; });
    const pageResponse = (page: number, title = 'Event on page ' + page) =>
      response([makeEvent({ id: 'page-' + page, title })], page, 2);
    const requests: Array<{ page: number; signal?: AbortSignal | null }> = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input, options) => {
      const page = Number(new URL(String(input), 'http://localhost').searchParams.get('page'));
      requests.push({ page, signal: options?.signal });
      return requests.length === 2 ? pending : pageResponse(page);
    });
    render(<MemoryRouter initialEntries={['/events']}><EventsDiscoveryPage /></MemoryRouter>);

    expect(await screen.findByText('Event on page 1')).toBeInTheDocument();
    const [stream] = vi.mocked(useEventStream).mock.calls.filter(([options]) =>
      options.enabled === true && options.topics.includes('public:events')
    ).pop()!;
    await act(async () => stream.onEvent([]));
    expect(requests.map(({ page }) => page)).toEqual([1, 1]);

    fireEvent.click(screen.getByRole('button', { name: 'Load more events' }));
    expect(await screen.findByText('Event on page 2')).toBeInTheDocument();
    expect(requests[1].signal?.aborted).toBe(true);
    await act(async () => finishRefresh(pageResponse(1, 'Outdated first page')));

    expect(screen.getByText('Event on page 2')).toBeInTheDocument();
    expect(screen.queryByText('Outdated first page')).not.toBeInTheDocument();
  });

  it('round 2: Back to a smaller page shows only the pages in the URL, Forward shows them again without refetching', async () => {
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const requestedPage = Number(new URL(String(input), 'http://localhost').searchParams.get('page'));
      return response([makeEvent({ id: `event-${requestedPage}`, title: `Sự kiện trang ${requestedPage}` })], requestedPage, 3);
    });
    render(<MemoryRouter initialEntries={['/events']}><Routes><Route path="/events" element={<><EventsDiscoveryPage /><LocationProbe /></>} /></Routes></MemoryRouter>);
    expect(await screen.findByText('Sự kiện trang 1')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Load more events' }));
    expect(await screen.findByText('Sự kiện trang 2')).toBeInTheDocument();
    await waitFor(() => expect(screen.getByRole('button', { name: 'Load more events' })).not.toBeDisabled());
    fireEvent.click(screen.getByRole('button', { name: 'Load more events' }));
    expect(await screen.findByText('Sự kiện trang 3')).toBeInTheDocument();
    expect(fetchMock).toHaveBeenCalledTimes(3);

    fireEvent.click(screen.getByText('Back'));
    fireEvent.click(screen.getByText('Back'));
    await waitFor(() => expect(screen.getByTestId('location')).toHaveTextContent(/^$/));
    expect(screen.getByText('Sự kiện trang 1')).toBeInTheDocument();
    expect(screen.queryByText('Sự kiện trang 2')).not.toBeInTheDocument();
    expect(screen.queryByText('Sự kiện trang 3')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Load more events' })).toBeInTheDocument();

    fireEvent.click(screen.getByText('Forward'));
    fireEvent.click(screen.getByText('Forward'));
    await waitFor(() => expect(screen.getByTestId('location')).toHaveTextContent('page=3'));
    expect(screen.getByText('Sự kiện trang 2')).toBeInTheDocument();
    expect(screen.getByText('Sự kiện trang 3')).toBeInTheDocument();
    expect(fetchMock).toHaveBeenCalledTimes(3);
  });

  it('caps a large ?page=N deep link and never sends parallel page requests', async () => {
    let inFlight = 0;
    let maxInFlight = 0;
    const fetchMock = vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      inFlight += 1;
      maxInFlight = Math.max(maxInFlight, inFlight);
      const requestedPage = Number(new URL(String(input), 'http://localhost').searchParams.get('page'));
      await Promise.resolve();
      inFlight -= 1;
      return response([makeEvent({ id: `event-${requestedPage}`, title: `Trang ${requestedPage}` })], requestedPage, 500);
    });
    render(<MemoryRouter initialEntries={['/events?page=500']}><Routes><Route path="/events" element={<EventsDiscoveryPage />} /></Routes></MemoryRouter>);
    expect(await screen.findByText('Trang 3')).toBeInTheDocument();
    await waitFor(() => expect(screen.getByRole('button', { name: 'Load more events' })).not.toBeDisabled());
    expect(fetchMock).toHaveBeenCalledTimes(3);
    expect(maxInFlight).toBe(1);
  });

  it('sends the search text to the API as q instead of filtering loaded pages', async () => {
    const queries: Array<string | null> = [];
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const q = new URL(String(input), 'http://localhost').searchParams.get('q');
      queries.push(q);
      // The API matches "da nang" to "Đà Nẵng" (f_vn_fold); the page must not filter the reply again.
      return response(q ? [makeEvent({ id: 'match', title: 'Cloud Day Đà Nẵng' })] : [makeEvent({ id: 'other', title: 'Serverless Online' })], 1, q ? 1 : 4);
    });
    render(<MemoryRouter initialEntries={['/events']}><Routes><Route path="/events" element={<><EventsDiscoveryPage /><LocationProbe /></>} /></Routes></MemoryRouter>);
    expect(await screen.findByText('Serverless Online')).toBeInTheDocument();
    fireEvent.change(screen.getByPlaceholderText('Search by name or location…'), { target: { value: 'da nang' } });
    expect(await screen.findByText('Cloud Day Đà Nẵng')).toBeInTheDocument();
    expect(queries).toContain('da nang');
    expect(queries[0]).toBeNull();
    // A one-character query is too short for the API (2..100) and is not sent.
    fireEvent.change(screen.getByPlaceholderText('Search by name or location…'), { target: { value: 'd' } });
    await waitFor(() => expect(queries.at(-1)).toBeNull());
  });

  it('keeps Load more visible when the loaded pages have no match for the client-side filters', async () => {
    vi.spyOn(globalThis, 'fetch').mockImplementation(async (input) => {
      const requestedPage = Number(new URL(String(input), 'http://localhost').searchParams.get('page'));
      return response([makeEvent({ id: `p-${requestedPage}`, title: `Offline ${requestedPage}` })], requestedPage, 2);
    });
    render(<MemoryRouter initialEntries={['/events?location_type=online']}><Routes><Route path="/events" element={<EventsDiscoveryPage />} /></Routes></MemoryRouter>);
    expect(await screen.findByText('No matching events')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Load more events' })).toBeInTheDocument();
  });

  it('hides list filters when loading the event list fails', async () => {
    vi.spyOn(globalThis, 'fetch').mockResolvedValue(
      new Response(JSON.stringify({ error: 'network unavailable' }), { status: 400 }),
    );
    render(<MemoryRouter initialEntries={['/events']}><Routes><Route path="/events" element={<EventsDiscoveryPage />} /></Routes></MemoryRouter>);

    expect(await screen.findByRole('alert')).toHaveTextContent('Could not load events. Try again.');
    expect(screen.queryByPlaceholderText('Search by name or location…')).not.toBeInTheDocument();
    expect(screen.queryByRole('combobox', { name: 'Format' })).not.toBeInTheDocument();
  });

  it('aborts in-flight list requests when switching to Calendar and hides the search there', async () => {
    let signal: AbortSignal | undefined;
    vi.spyOn(globalThis, 'fetch').mockImplementation((_input, init) => {
      signal = init?.signal as AbortSignal;
      return new Promise<Response>(() => undefined);
    });
    render(<MemoryRouter initialEntries={['/events']}><Routes><Route path="/events" element={<EventsDiscoveryPage />} /></Routes></MemoryRouter>);
    await waitFor(() => expect(signal).toBeDefined());
    fireEvent.click(screen.getByRole('button', { name: 'Calendar' }));
    await waitFor(() => expect(signal?.aborted).toBe(true));
    expect(await screen.findByTestId('events-calendar')).toBeInTheDocument();
    expect(screen.queryByPlaceholderText('Search by name or location…')).not.toBeInTheDocument();
  });

  it('keeps list-only filters, month and list page in history and resets the active view', async () => {
    const series = { id: 'series-id', slug: 'cloud', title: 'Cloud series', region: null, is_archived: false };
    vi.spyOn(globalThis, 'fetch').mockImplementation(async () => response([makeEvent({ series, topic_tags: ['AWS'] })]));
    const criteria = 'q=cloud&location_type=in_person&available=1&cfp=1&month=2026-12&series=series-id&tag=AWS&page=2';
    render(<MemoryRouter initialEntries={[`/events?${criteria}`]}><Routes><Route path="/events" element={<><EventsDiscoveryPage /><LocationProbe /></>} /></Routes></MemoryRouter>);

    expect(await screen.findByRole('option', { name: 'Cloud series' })).toHaveValue('series-id');
    fireEvent.click(screen.getByRole('button', { name: 'Calendar' }));
    const calendar = await screen.findByTestId('events-calendar');
    expect(calendar).toHaveAttribute('data-cfp-only', 'true');
    expect(calendar).toHaveAttribute('data-format', 'in_person');
    expect(calendar).toHaveAttribute('data-search', '');
    expect(screen.getByText(/Applied only in List view.*Search, Spots available, Series, Tag/)).toBeInTheDocument();
    expect(screen.queryByRole('combobox', { name: 'Month' })).not.toBeInTheDocument();
    expect(screen.queryByRole('combobox', { name: 'Series' })).not.toBeInTheDocument();
    expect(screen.getByTestId('location')).toHaveTextContent(criteria);

    fireEvent.click(screen.getByRole('button', { name: 'Next month' }));
    expect(calendar).toHaveAttribute('data-month', '2027-01');
    fireEvent.click(screen.getByText('Back'));
    expect(calendar).toHaveAttribute('data-month', '2026-12');
    fireEvent.click(screen.getByRole('button', { name: 'Reset filters' }));
    expect(calendar).toHaveAttribute('data-format', '');
    expect(calendar).toHaveAttribute('data-cfp-only', 'false');
    expect(calendar).toHaveAttribute('data-month', '2026-12');
    expect(screen.getByTestId('location')).not.toHaveTextContent(/location_type=|cfp=|page=/);

    fireEvent.click(screen.getByRole('button', { name: 'List' }));
    expect(screen.getByRole('searchbox', { name: 'Search events' })).toHaveValue('cloud');
    expect(screen.getByRole('checkbox', { name: 'Spots available' })).toBeChecked();
    expect(screen.getByRole('combobox', { name: 'Series' })).toHaveValue('series-id');
    expect(screen.getByRole('button', { name: /Tag: #AWS/ })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Reset filters' }));
    expect(screen.getByTestId('location')).toHaveTextContent(/^$/);
    expect(screen.getByRole('button', { name: 'Reset filters' })).toBeDisabled();
  });

  it('uses one List | Calendar toggle and passes CFP mode through', async () => {
    render(<MemoryRouter initialEntries={['/events?tab=cfp&view=calendar']}><Routes><Route path="/events" element={<EventsDiscoveryPage />} /></Routes></MemoryRouter>);
    const calendar = await screen.findByTestId('events-calendar');
    expect(calendar).toHaveAttribute('data-cfp-only', 'true');
    expect(calendar).toHaveAttribute('data-period', 'all');
    const toggle = screen.getByRole('group', { name: 'View mode' });
    expect(within(toggle).getByRole('button', { name: 'Calendar' })).toHaveAttribute('aria-pressed', 'true');
    expect(within(toggle).getByRole('button', { name: 'List' })).toHaveAttribute('aria-pressed', 'false');
    expect(screen.getAllByRole('button', { name: 'List' })).toHaveLength(1);
  });
});
