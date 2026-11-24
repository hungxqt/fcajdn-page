import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { EventSummaryView, ListResponse } from '../../types/api';
import { apiFetch, ApiError } from '../api';
import type { CalendarFilters, CalendarRange } from '../eventCalendar';
import { fetchCalendarEvents } from '../eventCalendarApi';

vi.mock('../api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../api')>();
  return {
    ...actual,
    apiFetch: vi.fn(),
  };
});

const mockedApiFetch = vi.mocked(apiFetch);

function makeEvent(id: string, title = `Event ${id}`): EventSummaryView {
  return {
    id,
    title,
    status: 'published',
    starts_at: '2026-11-10T02:00:00Z',
    ends_at: '2026-11-10T04:00:00Z',
    timezone: 'Asia/Ho_Chi_Minh',
    location: {
      type: 'online',
      venue_name: null,
      venue_address: null,
      online_url: null,
    },
    capacity: 100,
    registered_count: 10,
    seats_remaining: 90,
    registration_opens_at: null,
    registration_closes_at: null,
    registration_window: {
      opens_at: null,
      closes_at: null,
      is_open: true,
    },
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
    has_recap: false,
    has_recording: false,
    series: null,
    topic_tags: [],
    created_at: '2026-11-01T00:00:00Z',
    updated_at: '2026-11-01T00:00:00Z',
  };
}

const defaultRange: CalendarRange = {
  from: '2026-11-01T00:00:00+07:00',
  to: '2026-12-01T00:00:00+07:00',
};

const defaultFilters: CalendarFilters = {
  status: 'all',
  locationType: '',
  q: '',
};

describe('fetchCalendarEvents', () => {
  beforeEach(() => {
    mockedApiFetch.mockReset();
  });

  it('loads 101 events sequentially across 2 pages with explicit status, overlap mode, bounds, and signal', async () => {
    const controller = new AbortController();
    const page1Events = Array.from({ length: 100 }, (_, i) => makeEvent(`ev-${i + 1}`));
    const page2Events = [makeEvent('ev-101')];

    mockedApiFetch
      .mockResolvedValueOnce({
        data: page1Events,
        meta: { page: 1, page_size: 100, total_pages: 2, total_items: 101 },
      } satisfies ListResponse<EventSummaryView>)
      .mockResolvedValueOnce({
        data: page2Events,
        meta: { page: 2, page_size: 100, total_pages: 2, total_items: 101 },
      } satisfies ListResponse<EventSummaryView>);

    const result = await fetchCalendarEvents(defaultRange, defaultFilters, controller.signal);

    expect(result).toHaveLength(101);
    expect(new Set(result.map((e) => e.id)).size).toBe(101);
    expect(mockedApiFetch).toHaveBeenCalledTimes(2);

    expect(mockedApiFetch).toHaveBeenNthCalledWith(1, '/api/v1/events', {
      query: {
        status: 'all',
        date_mode: 'overlap',
        from: defaultRange.from,
        to: defaultRange.to,
        location_type: undefined,
        q: undefined,
        sort: 'starts_at',
        page: 1,
        page_size: 100,
      },
      signal: controller.signal,
    });
    expect(mockedApiFetch).toHaveBeenNthCalledWith(2, '/api/v1/events', {
      query: {
        status: 'all',
        date_mode: 'overlap',
        from: defaultRange.from,
        to: defaultRange.to,
        location_type: undefined,
        q: undefined,
        sort: 'starts_at',
        page: 2,
        page_size: 100,
      },
      signal: controller.signal,
    });
  });

  it('forwards locationType and normalized q (>= 2 chars, <= 100 chars) while omitting 1-char q', async () => {
    const controller = new AbortController();
    mockedApiFetch.mockResolvedValue({
      data: [],
      meta: { page: 1, page_size: 100, total_pages: 0, total_items: 0 },
    } satisfies ListResponse<EventSummaryView>);

    await fetchCalendarEvents(
      defaultRange,
      { status: 'published', locationType: 'hybrid', q: ' a ' },
      controller.signal,
    );
    expect(mockedApiFetch).toHaveBeenLastCalledWith('/api/v1/events', {
      query: {
        status: 'published',
        date_mode: 'overlap',
        from: defaultRange.from,
        to: defaultRange.to,
        location_type: 'hybrid',
        q: undefined,
        sort: 'starts_at',
        page: 1,
        page_size: 100,
      },
      signal: controller.signal,
    });

    await fetchCalendarEvents(
      defaultRange,
      { status: 'published', locationType: 'online', q: `  ${'r'.repeat(120)}  ` },
      controller.signal,
    );
    expect(mockedApiFetch).toHaveBeenLastCalledWith('/api/v1/events', {
      query: {
        status: 'published',
        date_mode: 'overlap',
        from: defaultRange.from,
        to: defaultRange.to,
        location_type: 'online',
        q: 'r'.repeat(100),
        sort: 'starts_at',
        page: 1,
        page_size: 100,
      },
      signal: controller.signal,
    });
  });

  it('permits backend empty-list metadata convention when total_items=0 and total_pages=0 or 1', async () => {
    const controller = new AbortController();
    mockedApiFetch.mockResolvedValueOnce({
      data: [],
      meta: { page: 1, page_size: 100, total_pages: 0, total_items: 0 },
    } satisfies ListResponse<EventSummaryView>);

    await expect(
      fetchCalendarEvents(defaultRange, defaultFilters, controller.signal),
    ).resolves.toEqual([]);
    expect(mockedApiFetch).toHaveBeenCalledTimes(1);

    mockedApiFetch.mockResolvedValueOnce({
      data: [],
      meta: { page: 1, page_size: 100, total_pages: 1, total_items: 0 },
    } satisfies ListResponse<EventSummaryView>);

    await expect(
      fetchCalendarEvents(defaultRange, defaultFilters, controller.signal),
    ).resolves.toEqual([]);

    mockedApiFetch.mockResolvedValueOnce({
      data: [makeEvent('ghost-1')],
      meta: { page: 1, page_size: 100, total_pages: 0, total_items: 0 },
    } satisfies ListResponse<EventSummaryView>);

    await expect(
      fetchCalendarEvents(defaultRange, defaultFilters, controller.signal),
    ).rejects.toThrow('The event list changed. Reload and try again.');
  });

  it('rejects instead of returning partial results when page 2 fails', async () => {
    const controller = new AbortController();
    const page1Events = Array.from({ length: 100 }, (_, i) => makeEvent(`ev-${i + 1}`));
    mockedApiFetch
      .mockResolvedValueOnce({
        data: page1Events,
        meta: { page: 1, page_size: 100, total_pages: 2, total_items: 101 },
      } satisfies ListResponse<EventSummaryView>)
      .mockRejectedValueOnce(
        new ApiError({
          status: 503,
          code: 'service_unavailable',
          description: 'Service unavailable',
        }),
      );

    await expect(
      fetchCalendarEvents(defaultRange, defaultFilters, controller.signal),
    ).rejects.toBeInstanceOf(ApiError);
  });

  it('aborts cleanly before page 1 or between pages without fetching subsequent pages', async () => {
    const alreadyAborted = new AbortController();
    alreadyAborted.abort();

    await expect(
      fetchCalendarEvents(defaultRange, defaultFilters, alreadyAborted.signal),
    ).rejects.toMatchObject({ name: 'AbortError' });
    expect(mockedApiFetch).not.toHaveBeenCalled();

    const betweenPages = new AbortController();
    const page1Events = Array.from({ length: 100 }, (_, i) => makeEvent(`ev-${i + 1}`));
    mockedApiFetch.mockImplementationOnce(async () => {
      betweenPages.abort();
      return {
        data: page1Events,
        meta: { page: 1, page_size: 100, total_pages: 2, total_items: 101 },
      } satisfies ListResponse<EventSummaryView>;
    });

    await expect(
      fetchCalendarEvents(defaultRange, defaultFilters, betweenPages.signal),
    ).rejects.toMatchObject({ name: 'AbortError' });
    expect(mockedApiFetch).toHaveBeenCalledTimes(1);
  });

  it('rejects when total_items or total_pages changes mid-load', async () => {
    const controller = new AbortController();
    const page1Events = Array.from({ length: 100 }, (_, i) => makeEvent(`ev-${i + 1}`));

    mockedApiFetch
      .mockResolvedValueOnce({
        data: page1Events,
        meta: { page: 1, page_size: 100, total_pages: 2, total_items: 101 },
      } satisfies ListResponse<EventSummaryView>)
      .mockResolvedValueOnce({
        data: [makeEvent('ev-101'), makeEvent('ev-102')],
        meta: { page: 2, page_size: 100, total_pages: 2, total_items: 102 },
      } satisfies ListResponse<EventSummaryView>);

    await expect(
      fetchCalendarEvents(defaultRange, defaultFilters, controller.signal),
    ).rejects.toThrow('The event list changed. Reload and try again.');
  });

  it('rejects duplicate event IDs across pages', async () => {
    const controller = new AbortController();
    const page1Events = Array.from({ length: 100 }, (_, i) => makeEvent(`ev-${i + 1}`));

    mockedApiFetch
      .mockResolvedValueOnce({
        data: page1Events,
        meta: { page: 1, page_size: 100, total_pages: 2, total_items: 101 },
      } satisfies ListResponse<EventSummaryView>)
      .mockResolvedValueOnce({
        data: [makeEvent('ev-1')],
        meta: { page: 2, page_size: 100, total_pages: 2, total_items: 101 },
      } satisfies ListResponse<EventSummaryView>);

    await expect(
      fetchCalendarEvents(defaultRange, defaultFilters, controller.signal),
    ).rejects.toThrow('The event list changed. Reload and try again.');
  });

  it('rejects immediately on page 1 when total_items > 5000 or total_pages > 50 without further fetches', async () => {
    const controller = new AbortController();
    const page1Events = Array.from({ length: 100 }, (_, i) => makeEvent(`ev-${i + 1}`));

    mockedApiFetch.mockResolvedValueOnce({
      data: page1Events,
      meta: { page: 1, page_size: 100, total_pages: 51, total_items: 5001 },
    } satisfies ListResponse<EventSummaryView>);

    await expect(
      fetchCalendarEvents(defaultRange, defaultFilters, controller.signal),
    ).rejects.toThrow('There are too many events in this range. Add a filter.');
    expect(mockedApiFetch).toHaveBeenCalledTimes(1);

    mockedApiFetch.mockResolvedValueOnce({
      data: page1Events,
      meta: { page: 1, page_size: 100, total_pages: 51, total_items: 5000 },
    } satisfies ListResponse<EventSummaryView>);

    await expect(
      fetchCalendarEvents(defaultRange, defaultFilters, controller.signal),
    ).rejects.toThrow('There are too many events in this range. Add a filter.');
    expect(mockedApiFetch).toHaveBeenCalledTimes(2);
  });

  it('rejects when collected item count does not match total_items after all pages', async () => {
    const controller = new AbortController();
    const page1Events = Array.from({ length: 100 }, (_, i) => makeEvent(`ev-${i + 1}`));

    mockedApiFetch
      .mockResolvedValueOnce({
        data: page1Events,
        meta: { page: 1, page_size: 100, total_pages: 2, total_items: 101 },
      } satisfies ListResponse<EventSummaryView>)
      .mockResolvedValueOnce({
        data: [],
        meta: { page: 2, page_size: 100, total_pages: 2, total_items: 101 },
      } satisfies ListResponse<EventSummaryView>);

    await expect(
      fetchCalendarEvents(defaultRange, defaultFilters, controller.signal),
    ).rejects.toThrow('The event list changed. Reload and try again.');
  });

  it('allows exactly 5000 items across 50 pages', async () => {
    const controller = new AbortController();
    mockedApiFetch.mockImplementation(async (_path, options) => {
      const page = Number(options?.query?.page ?? 1);
      const offset = (page - 1) * 100;
      const data = Array.from({ length: 100 }, (_, i) => makeEvent(`ev-${offset + i + 1}`));
      return {
        data,
        meta: { page, page_size: 100, total_pages: 50, total_items: 5000 },
      } satisfies ListResponse<EventSummaryView>;
    });

    const result = await fetchCalendarEvents(defaultRange, defaultFilters, controller.signal);
    expect(result).toHaveLength(5000);
    expect(mockedApiFetch).toHaveBeenCalledTimes(50);
  });

  it('rejects a superseded range when its AbortController is aborted before settling', async () => {
    const novController = new AbortController();
    const decController = new AbortController();
    const decRange: CalendarRange = {
      from: '2026-12-01T00:00:00+07:00',
      to: '2027-01-01T00:00:00+07:00',
    };

    let resolveNov!: (value: ListResponse<EventSummaryView>) => void;
    const pendingNov = new Promise<ListResponse<EventSummaryView>>((resolve) => {
      resolveNov = resolve;
    });

    mockedApiFetch
      .mockReturnValueOnce(pendingNov)
      .mockResolvedValueOnce({
        data: [makeEvent('dec-1')],
        meta: { page: 1, page_size: 100, total_pages: 1, total_items: 1 },
      } satisfies ListResponse<EventSummaryView>);

    const novLoad = fetchCalendarEvents(defaultRange, defaultFilters, novController.signal);
    novController.abort();

    const decLoad = fetchCalendarEvents(decRange, defaultFilters, decController.signal);

    resolveNov({
      data: [makeEvent('nov-1')],
      meta: { page: 1, page_size: 100, total_pages: 1, total_items: 1 },
    });

    await expect(novLoad).rejects.toMatchObject({ name: 'AbortError' });
    await expect(decLoad).resolves.toMatchObject([{ id: 'dec-1' }]);
  });
});
