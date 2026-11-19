import { apiFetch } from './api';
import {
  MIN_CALENDAR_SEARCH_LENGTH,
  normalizeCalendarSearchQuery,
  type CalendarFilters,
  type CalendarRange,
} from './eventCalendar';
import { hasMinSearchTermLength } from './search';
import type { EventSummaryView, ListResponse, PageMeta } from '../types/api';

export const CALENDAR_PAGE_SIZE = 100;
export const MAX_CALENDAR_PAGES = 50;
export const MAX_CALENDAR_EVENTS = 5000;
export const CALENDAR_CHANGED_ERROR_MESSAGE =
  'Danh sách sự kiện đã thay đổi. Vui lòng tải lại.';
export const CALENDAR_TOO_MANY_EVENTS_ERROR_MESSAGE =
  'Có quá nhiều sự kiện trong khoảng này. Hãy thêm bộ lọc.';

function createAbortError(): DOMException {
  return new DOMException('Aborted', 'AbortError');
}

function throwIfAborted(signal?: AbortSignal): void {
  if (signal?.aborted) {
    throw createAbortError();
  }
}

function isNonNegativeInt(value: unknown): value is number {
  return typeof value === 'number' && Number.isInteger(value) && value >= 0;
}

function validatePageResponse(
  response: ListResponse<EventSummaryView>,
  expectedPage: number,
): PageMeta {
  if (
    !response ||
    !Array.isArray(response.data) ||
    !response.meta ||
    typeof response.meta !== 'object'
  ) {
    throw new Error(CALENDAR_CHANGED_ERROR_MESSAGE);
  }
  const { meta } = response;
  if (
    !isNonNegativeInt(meta.page) ||
    !isNonNegativeInt(meta.page_size) ||
    !isNonNegativeInt(meta.total_pages) ||
    !isNonNegativeInt(meta.total_items) ||
    meta.page !== expectedPage ||
    meta.page_size < 1 ||
    response.data.length > meta.page_size
  ) {
    throw new Error(CALENDAR_CHANGED_ERROR_MESSAGE);
  }
  return meta;
}

/**
 * Load every page of a bounded calendar interval sequentially, rejecting partial results,
 * concurrent list mutations, aborted signals, or ranges exceeding 50 pages / 5,000 events.
 */
export async function fetchCalendarEvents(
  range: CalendarRange,
  filters: CalendarFilters,
  signal?: AbortSignal,
): Promise<EventSummaryView[]> {
  const normalizedQ = normalizeCalendarSearchQuery(filters.q);
  const queryBase = {
    status: filters.status,
    date_mode: 'overlap' as const,
    from: range.from,
    to: range.to,
    location_type: filters.locationType || undefined,
    q: hasMinSearchTermLength(normalizedQ, MIN_CALENDAR_SEARCH_LENGTH) ? normalizedQ : undefined,
    sort: 'starts_at' as const,
    page_size: CALENDAR_PAGE_SIZE,
  };

  const events: EventSummaryView[] = [];
  const seenIds = new Set<string>();
  let expectedMeta: PageMeta | null = null;
  let page = 1;

  while (true) {
    throwIfAborted(signal);

    const response = await apiFetch<ListResponse<EventSummaryView>>('/api/v1/events', {
      query: { ...queryBase, page },
      signal,
    });

    throwIfAborted(signal);

    const meta = validatePageResponse(response, page);

    if (expectedMeta === null) {
      if (meta.total_items === 0) {
        // Backend uses total_pages=0 for empty queries; permit 0 or 1 when data is empty.
        if ((meta.total_pages !== 0 && meta.total_pages !== 1) || response.data.length !== 0) {
          throw new Error(CALENDAR_CHANGED_ERROR_MESSAGE);
        }
        return [];
      }

      if (meta.total_items > MAX_CALENDAR_EVENTS || meta.total_pages > MAX_CALENDAR_PAGES) {
        throw new Error(CALENDAR_TOO_MANY_EVENTS_ERROR_MESSAGE);
      }

      if (meta.total_pages < 1) {
        throw new Error(CALENDAR_CHANGED_ERROR_MESSAGE);
      }

      expectedMeta = meta;
    } else if (
      meta.total_items !== expectedMeta.total_items ||
      meta.total_pages !== expectedMeta.total_pages ||
      meta.page_size !== expectedMeta.page_size
    ) {
      throw new Error(CALENDAR_CHANGED_ERROR_MESSAGE);
    }

    for (const item of response.data) {
      if (!item || typeof item.id !== 'string' || !item.id || seenIds.has(item.id)) {
        throw new Error(CALENDAR_CHANGED_ERROR_MESSAGE);
      }
      seenIds.add(item.id);
      events.push(item);
    }

    if (events.length > expectedMeta.total_items) {
      throw new Error(CALENDAR_CHANGED_ERROR_MESSAGE);
    }

    if (page >= expectedMeta.total_pages) {
      break;
    }
    page += 1;
  }

  if (expectedMeta && events.length !== expectedMeta.total_items) {
    throw new Error(CALENDAR_CHANGED_ERROR_MESSAGE);
  }

  return events;
}
