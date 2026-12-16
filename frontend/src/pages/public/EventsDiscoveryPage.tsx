import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { CalendarDays, CalendarPlus, List, RotateCcw, Search } from 'lucide-react';
import { apiFetch, buildPublicCalendarFeedUrl } from '@/lib/api';
import { eventDateKey } from '@/lib/eventFormat';
import { getCalendarMonth, normalizeCalendarSearchQuery } from '@/lib/eventCalendar';
import { hasMinSearchTermLength, replaceControlCharsWithSpace } from '@/lib/search';
import { useDocumentTitle } from '@/lib/useDocumentTitle';
import type { EventSeriesSummaryView, EventSummaryView, ListResponse, LocationType } from '@/types/api';
import { useOptionalAuth } from '@/context/AuthContext';
import { useEventStream } from '@/hooks/useEventStream';
import { useRefreshCoordinator } from '@/hooks/useRefreshCoordinator';
import { useEventRecommendations } from '@/components/events/useEventRecommendations';
import { ACCOUNT_PATHS } from '@/lib/redirect';
import { Input } from '@/components/ui/Input';
import { Button } from '@/components/ui/Button';
import { Checkbox } from '@/components/ui/Checkbox';
import { NativeSelect } from '@/components/ui/NativeSelect';
import { CalendarSubscribeDialog } from '@/components/calendar/CalendarSubscribeDialog';
import { DateGroupedEventList } from '@/components/events/DateGroupedEventList';

const EventsCalendar = lazy(() =>
  import('@/components/events/EventsCalendar').then((module) => ({ default: module.EventsCalendar })),
);

type DiscoveryView = 'list' | 'calendar';
/** '' = all events (default), otherwise a YYYY-MM month. */
type MonthFilter = string;

const MONTHS_AHEAD = 6;
const MONTHS_BACK = 12;
const MONTH_PATTERN = /^\d{4}-(0[1-9]|1[0-2])$/;
const LIST_PAGE_SIZE = 100;
/** A `?page=N` deep link loads at most this many pages at once; Load more then adds one page per click. */
const MAX_DEEP_LINK_PAGES = 3;
/** Wait for typing to pause before asking the API (each change would otherwise be one request). */
const SEARCH_DEBOUNCE_MS = 300;

interface LoadedList {
  key: string;
  /** Rows of each loaded page in order: `pages[0]` is page 1. Kept so Back/Forward need no refetch. */
  pages: EventSummaryView[][];
  meta: ListResponse<EventSummaryView>['meta'] | null;
  loadedPages: number;
}

/** The `q` sent to the API: no control characters, at most 100 code points, empty when too short. */
function apiSearchQuery(raw: string): string {
  const normalized = normalizeCalendarSearchQuery(replaceControlCharsWithSpace(raw));
  return hasMinSearchTermLength(normalized) ? normalized : '';
}

const locationOptions: Array<{ value: '' | LocationType; label: string }> = [
  { value: '', label: 'All formats' },
  { value: 'in_person', label: 'In person' },
  { value: 'online', label: 'Online' },
  { value: 'hybrid', label: 'Hybrid' },
];

function monthKey(year: number, monthIndex: number): string {
  const date = new Date(Date.UTC(year, monthIndex, 1));
  return `${date.getUTCFullYear()}-${String(date.getUTCMonth() + 1).padStart(2, '0')}`;
}

const monthLabel = new Intl.DateTimeFormat('en-US', { month: 'long', year: 'numeric', timeZone: 'UTC' });

function monthOptions(selected: string): Array<{ value: string; label: string }> {
  const [year, month] = getCalendarMonth(new Date()).split('-').map(Number);
  const keys = new Set<string>();
  for (let offset = MONTHS_AHEAD; offset >= -MONTHS_BACK; offset -= 1) keys.add(monthKey(year, month - 1 + offset));
  if (MONTH_PATTERN.test(selected)) keys.add(selected);
  return [...keys]
    .sort((a, b) => b.localeCompare(a))
    .map((key) => {
      const [year, month] = key.split('-').map(Number);
      return { value: key, label: monthLabel.format(new Date(Date.UTC(year, month - 1, 1))) };
    });
}

/** Reads the month filter; anything that is not a YYYY-MM month (including legacy ?tab= and ?month=all links) means all events. */
function parseMonth(searchParams: URLSearchParams): MonthFilter {
  const month = searchParams.get('month') || '';
  return MONTH_PATTERN.test(month) ? month : '';
}

function ListSkeleton() {
  return (
    <div role="status" aria-label="Loading event list" className="ui-flex ui-flex-col ui-gap-3 animate-pulse motion-reduce:animate-none">
      {[0, 1, 2].map((item) => <div key={item} className="h-ext-64 rounded-md bg-surface-muted md:h-8" />)}
      <span className="sr-only">Loading event list…</span>
    </div>
  );
}

export function EventsDiscoveryPage() {
  const auth = useOptionalAuth();
  const [searchParams, setSearchParams] = useSearchParams();
  const view: DiscoveryView = searchParams.get('view') === 'calendar' ? 'calendar' : 'list';
  useDocumentTitle(view === 'calendar' ? 'Event calendar' : 'Browse events');
  const month = parseMonth(searchParams);
  const page = Math.max(1, Math.floor(Number(searchParams.get('page') || '1')) || 1);
  const search = searchParams.get('q') || '';
  const locationFilter = (['in_person', 'online', 'hybrid'] as const).includes(searchParams.get('location_type') as LocationType)
    ? searchParams.get('location_type') as LocationType
    : '';
  const availableOnly = searchParams.get('available') === '1';
  const cfpOnly = searchParams.get('cfp') === '1' || searchParams.get('tab') === 'cfp';
  const seriesFilter = searchParams.get('series') || '';
  const tagFilter = searchParams.get('tag') || '';

  const [list, setList] = useState<LoadedList | null>(null);
  const listRef = useRef<LoadedList | null>(null);
  const coordinator = useRefreshCoordinator();
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState(false);
  const [retry, setRetry] = useState(0);
  const [subscribeDialogOpen, setSubscribeDialogOpen] = useState(false);
  const searchQuery = apiSearchQuery(search);
  const [apiQuery, setApiQuery] = useState(searchQuery);
  const listKey = `${apiQuery}\u0000${retry}`;
  const activeKeyRef = useRef(listKey);
  const activeViewRef = useRef(view);
  useEffect(() => {
    activeKeyRef.current = listKey;
  }, [listKey]);
  useEffect(() => {
    activeViewRef.current = view;
  }, [view]);

  useEffect(() => {
    if (searchQuery === apiQuery) return undefined;
    const timer = window.setTimeout(() => setApiQuery(searchQuery), SEARCH_DEBOUNCE_MS);
    return () => window.clearTimeout(timer);
  }, [apiQuery, searchQuery]);

  // BUG-05: the API does the (diacritic-insensitive) search; pages are fetched one after another
  // and appended, so Load more costs one request and a `?page=N` link at most MAX_DEEP_LINK_PAGES.
  useEffect(() => {
    if (view === 'calendar') {
      coordinator.cancelSilent();
      return undefined;
    }
    const key = listKey;
    const current = listRef.current?.key === key ? listRef.current : null;
    const start = current?.loadedPages ?? 0;
    const target = Math.min(page, Math.max(start + 1, MAX_DEEP_LINK_PAGES));
    if (current && (start >= target || (current.meta && current.meta.page >= current.meta.total_pages))) {
      // Nothing to fetch (for example back from the calendar); make sure no spinner is left over.
      let active = true;
      Promise.resolve().then(() => { if (active) setLoading(false); });
      return () => { active = false; };
    }
    const handle = coordinator.beginNormal();
    Promise.resolve()
      .then(async () => {
        if (!handle.isCurrent()) return;
        setLoading(true);
        setError(false);
        let state: LoadedList = current ?? { key, pages: [], meta: null, loadedPages: 0 };
        if (!current) {
          listRef.current = state;
          setList(state);
        }
        for (let next = start + 1; next <= target; next += 1) {
          const response = await apiFetch<ListResponse<EventSummaryView>>('/api/v1/events', {
            query: {
              status: 'all',
              page: next,
              page_size: LIST_PAGE_SIZE,
              sort: '-starts_at',
              q: apiQuery || undefined,
            },
            signal: handle.signal,
          });
          if (!handle.isCurrent() || activeKeyRef.current !== key || activeViewRef.current === 'calendar') return;
          state = {
            key,
            pages: [...state.pages, response.data],
            meta: response.meta,
            loadedPages: next,
          };
          listRef.current = state;
          setList(state);
          if (response.meta.page >= response.meta.total_pages) break;
        }
      })
      .catch((reason: unknown) => {
        if (reason instanceof DOMException && reason.name === 'AbortError') return;
        if (handle.isCurrent() && activeKeyRef.current === key) setError(true);
      })
      .finally(() => {
        const shouldClear = handle.isLatestNormal();
        handle.finish();
        if (shouldClear) setLoading(false);
      });
    return () => handle.cancel();
  }, [apiQuery, coordinator, listKey, page, view]);

  const reloadListSilent = useCallback(() => {
    if (view === 'calendar') return;
    const key = `${apiQuery}\u0000${retry}`;
    const queryStr = apiQuery;
    const requestedPage = page;
    coordinator.requestSilent(async (handle) => {
      const isStale = () =>
        !handle.isCurrent() ||
        activeViewRef.current === 'calendar' ||
        activeKeyRef.current !== key;
      if (isStale()) return;
      const current = listRef.current?.key === key ? listRef.current : null;
      const pagesToFetch = Math.max(
        1,
        current ? current.loadedPages : Math.min(requestedPage, MAX_DEEP_LINK_PAGES),
      );
      try {
        const pages: EventSummaryView[][] = [];
        let meta: ListResponse<EventSummaryView>['meta'] | null = null;
        let loadedPages = 0;
        for (let p = 1; p <= pagesToFetch; p += 1) {
          const response = await apiFetch<ListResponse<EventSummaryView>>('/api/v1/events', {
            query: {
              status: 'all',
              page: p,
              page_size: LIST_PAGE_SIZE,
              sort: '-starts_at',
              q: queryStr || undefined,
            },
            signal: handle.signal,
          });
          if (isStale()) return;
          pages.push(response.data);
          meta = response.meta;
          loadedPages = p;
          if (response.meta.page >= response.meta.total_pages) break;
        }
        if (isStale()) return;
        const nextState: LoadedList = { key, pages, meta, loadedPages };
        listRef.current = nextState;
        setList(nextState);
        setError(false);
      } catch (reason: unknown) {
        if (reason instanceof DOMException && reason.name === 'AbortError') return;
      }
    });
  }, [apiQuery, coordinator, page, retry, view]);

  useEventStream({
    module: 'realtime.public_events',
    topics: ['public:events'],
    enabled: view !== 'calendar',
    onEvent: reloadListSilent,
    onResync: reloadListSilent,
  });

  // Show only up to the page in the URL, so Back to a smaller `page` shows fewer rows (cached pages
  // beyond it come back on Forward without a new request).
  const shownPages = list?.key === listKey ? Math.min(page, list.loadedPages) : 0;
  const events = useMemo(() => {
    const seen = new Set<string>();
    const rows: EventSummaryView[] = [];
    for (const pageRows of list?.pages.slice(0, shownPages) ?? []) {
      for (const item of pageRows) {
        if (!seen.has(item.id)) {
          seen.add(item.id);
          rows.push(item);
        }
      }
    }
    return rows;
  }, [list, shownPages]);
  const meta = list?.key === listKey ? list.meta : null;
  const loadedPages = shownPages;
  const hasMorePages = Boolean(meta && shownPages < meta.total_pages);
  const searchPending = searchQuery !== apiQuery;

  const seriesOptions = useMemo(() => {
    const bySlug = new Map<string, EventSeriesSummaryView>();
    for (const ev of events) {
      if (ev.series && !bySlug.has(ev.series.slug)) {
        bySlug.set(ev.series.slug, ev.series);
      }
    }
    return Array.from(bySlug.values()).sort((a, b) => a.title.localeCompare(b.title));
  }, [events]);

  const visibleEvents = useMemo(() => events.filter((event) => {
    if (month && !eventDateKey(event.starts_at).startsWith(month)) return false;
    if (cfpOnly && !event.speaker_application_window.is_open) return false;
    if (locationFilter && event.location.type !== locationFilter) return false;
    if (availableOnly && !event.registration_window?.is_open) return false;
    if (seriesFilter && event.series?.id !== seriesFilter && event.series?.slug !== seriesFilter) {
      return false;
    }
    if (
      tagFilter &&
      !(event.topic_tags ?? []).some((t) => t.toLocaleLowerCase('en-US') === tagFilter.toLocaleLowerCase('en-US'))
    ) {
      return false;
    }
    return true;
  }), [availableOnly, cfpOnly, events, locationFilter, month, seriesFilter, tagFilter]);

  const updateParams = (
    updates: Record<string, string | null>,
    options: { replace?: boolean; resetPage?: boolean } = {},
  ) => {
    const next = new URLSearchParams(searchParams);
    // Legacy tab/status links are folded into month and cfp on the first change.
    next.delete('tab');
    next.delete('status');
    if (cfpOnly && !('cfp' in updates)) next.set('cfp', '1');
    Object.entries(updates).forEach(([key, value]) => value ? next.set(key, value) : next.delete(key));
    if (options.resetPage) next.delete('page');
    setSearchParams(next, { replace: options.replace });
  };

  const clearFilters = () => updateParams(view === 'calendar'
    ? { location_type: null, cfp: null }
    : { q: null, location_type: null, available: null, cfp: null, month: null, series: null, tag: null },
  { resetPage: true });

  const listOnlyFilters = [
    search.trim() && 'Search',
    availableOnly && 'Spots available',
    seriesFilter && 'Series',
    tagFilter && 'Tag',
  ].filter(Boolean);

  const hasFilters =
    search.trim().length > 0 ||
    Boolean(locationFilter) ||
    availableOnly ||
    cfpOnly ||
    Boolean(month) ||
    Boolean(seriesFilter) ||
    Boolean(tagFilter);

  const canResetFilters = view === 'calendar' ? Boolean(locationFilter || cfpOnly) : hasFilters;
  const showPersonalization = view === 'list' && !hasFilters;
  const user = auth?.user ?? null;
  const recommendations = useEventRecommendations(user, 6, showPersonalization && Boolean(auth && auth.status !== 'loading'));
  const optedOut = recommendations?.mode === 'opted_out' || user?.personalization_enabled === false;
  const recommendationReasons = useMemo(() => {
    return new Map(optedOut ? [] : recommendations?.data.map(({ id, reasons }) => [id, reasons]));
  }, [recommendations, optedOut]);
  const hasInterests = recommendations?.has_profile_interests ?? Boolean(user?.technical_interests?.length);
  const promptForInterests = !optedOut && !hasInterests;

  const publicFeedUrl = buildPublicCalendarFeedUrl({
    series: seriesFilter || undefined,
    tag: tagFilter || undefined,
  });
  const feedCalendarName = seriesFilter
    ? `FCAJ Da Nang - ${seriesFilter}`
    : tagFilter
      ? `FCAJ Da Nang (#${tagFilter})`
      : 'FCAJ Da Nang Community Events';
  const calendarMonth = month || getCalendarMonth(new Date());
  const months = monthOptions(month);

  return (
    <div className="grid min-w-0 grid-cols-4 ui-gap-4 md:grid-cols-8 lg:grid-cols-12">
      <div className="col-span-4 min-w-0 md:col-span-8 lg:col-span-12">
        <header className="ui-flex ui-flex-wrap ui-items-end ui-justify-between ui-gap-4 border-0 border-b border-solid border-border-hairline pb-7 md:pb-8">
          <div className="min-w-0">
            <p className="ui-m-0 font-mono text-xs font-medium uppercase tracking-heading text-text-muted">Community calendar</p>
            <h1 className="ui-m-0 pt-3 text-balance text-2xl font-semibold leading-(--typography-heading-lg-line-height) tracking-(--typography-heading-lg-letter-spacing) text-text-strong sm:text-5xl sm:leading-(--typography-display-lg-line-height) sm:tracking-(--typography-display-lg-letter-spacing)">
              Discover events
            </h1>
          </div>
          <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
            <Button
              type="button"
              variant="outline"
              size="sm"
              className="min-h-ext-48"
              onClick={() => setSubscribeDialogOpen(true)}
            >
              <CalendarPlus className="size-ext-16" aria-hidden="true" />
              Subscribe (.ics)
            </Button>
            <div className="view-toggle" role="group" aria-label="View mode" data-slot="view-toggle">
              <button type="button" className="view-toggle-option" data-slot="view-toggle-option" aria-pressed={view === 'list'} onClick={() => updateParams({ view: null })}>
                <List className="size-ext-16" aria-hidden="true" /> List
              </button>
              <button type="button" className="view-toggle-option" data-slot="view-toggle-option" aria-pressed={view === 'calendar'} onClick={() => updateParams({ view: 'calendar' })}>
                <CalendarDays className="size-ext-16" aria-hidden="true" /> Calendar
              </button>
            </div>
          </div>
        </header>

        {view === 'calendar' || !error ? (
          <div className="grid min-w-0 grid-cols-1 ui-gap-3 pt-7 md:grid-cols-2 md:pt-8 lg:grid-cols-12" data-slot="event-filters">
            {view === 'list' ? (
              <label className="min-w-0 md:col-span-2 lg:col-span-4">
                <span className="sr-only">Search events</span>
                <span className="ui-flex ui-items-center ui-gap-3 min-w-0" data-slot="event-search">
                  <span className="grid size-ext-48 shrink-0 place-items-center rounded-md border border-solid border-border-default bg-surface-base text-text-muted shadow-ring" aria-hidden="true" data-slot="search-icon">
                    <Search className="size-ext-16" />
                  </span>
                  <Input
                    type="search"
                    value={search}
                    onChange={(event) => updateParams({ q: event.target.value || null }, { replace: true, resetPage: true })}
                    placeholder="Search by name or location…"
                    className="min-h-ext-48 min-w-0"
                  />
                </span>
              </label>
            ) : null}
            {view === 'list' ? (
              <label className="ui-flex ui-flex-col ui-gap-1 min-w-0 lg:col-span-2">
                <span className="sr-only">Month</span>
                <NativeSelect
                  className="filter-select min-h-ext-48 ui-w-full"
                  value={month}
                  onChange={(event) => updateParams({ month: event.target.value || null }, { resetPage: true })}
                >
                  <option value="">All events</option>
                  {months.map((option) => <option key={option.value} value={option.value}>{option.label}</option>)}
                </NativeSelect>
              </label>
            ) : null}
            <label className="ui-flex ui-flex-col ui-gap-1 min-w-0 lg:col-span-2">
              <span className="sr-only">Format</span>
              <NativeSelect
                className="filter-select min-h-ext-48 ui-w-full"
                value={locationFilter}
                onChange={(event) => updateParams({ location_type: event.target.value || null }, { resetPage: true })}
              >
                {locationOptions.map((option) => <option key={option.label} value={option.value}>{option.label}</option>)}
              </NativeSelect>
            </label>
            {view === 'list' && (seriesOptions.length > 0 || seriesFilter) ? (
              <label className="ui-flex ui-flex-col ui-gap-1 min-w-0 lg:col-span-2">
                <span className="sr-only">Series</span>
                <NativeSelect
                  className="filter-select min-h-ext-48 ui-w-full"
                  value={seriesFilter}
                  onChange={(event) => updateParams({ series: event.target.value || null }, { resetPage: true })}
                >
                  <option value="">All series</option>
                  {seriesOptions.map((item) => (
                    <option key={item.id} value={item.id === seriesFilter ? item.id : item.slug}>{item.title}</option>
                  ))}
                  {seriesFilter && !seriesOptions.some((item) => item.slug === seriesFilter || item.id === seriesFilter) ? (
                    <option value={seriesFilter}>{seriesFilter}</option>
                  ) : null}
                </NativeSelect>
              </label>
            ) : null}
            {view === 'list' && tagFilter ? (
              <div className="ui-flex ui-items-center lg:col-span-2">
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={() => updateParams({ tag: null }, { resetPage: true })}
                >
                  <span className="min-w-0 wrap-anywhere">Tag: #{tagFilter} ×</span>
                </Button>
              </div>
            ) : null}
            <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-4 min-h-ext-48 md:col-span-2 lg:col-span-4" data-slot="event-checkbox-filters">
              <label className="ui-flex ui-items-center ui-gap-2 cursor-pointer text-sm font-medium text-text-strong">
                <Checkbox
                  checked={cfpOnly}
                  onCheckedChange={(checked) => updateParams({ cfp: checked === true ? '1' : null }, { resetPage: true })}
                />
                CFP open
              </label>
              {view === 'list' ? (
                <label className="ui-flex ui-items-center ui-gap-2 cursor-pointer text-sm font-medium text-text-strong">
                  <Checkbox
                    checked={availableOnly}
                    onCheckedChange={(checked) => updateParams({ available: checked === true ? '1' : null }, { resetPage: true })}
                  />
                  Spots available
                </label>
              ) : null}
            </div>
            <div className="min-w-0 md:col-span-2 lg:col-span-2">
              <Button type="button" variant="outline" size="sm" className="min-h-ext-48" disabled={!canResetFilters} onClick={clearFilters}>
                <RotateCcw className="size-ext-16" aria-hidden="true" /> Reset filters
              </Button>
            </div>
            {view === 'calendar' && listOnlyFilters.length > 0 ? (
              <p role="status" className="ui-m-0 text-sm text-text-muted md:col-span-2 lg:col-span-12">
                Applied only in List view and saved when you switch back: {listOnlyFilters.join(', ')}.
              </p>
            ) : null}
          </div>
        ) : null}

        <div className="min-w-0 pt-7 md:pt-8">
          {view === 'calendar' ? (
            <Suspense fallback={<ListSkeleton />}>
              <EventsCalendar
                month={calendarMonth}
                period="all"
                filters={{ status: 'all', locationType: locationFilter, q: '' }}
                cfpOnly={cfpOnly}
                onMonthChange={(nextMonth) => updateParams({ month: nextMonth })}
              />
            </Suspense>
          ) : error ? (
            <div role="alert" className="rounded-md border border-solid border-status-error-ring bg-status-error-surface p-5 text-sm text-status-error-text">
              <p className="ui-m-0 ui-mb-ext-16">Could not load events. Try again.</p>
              <Button variant="destructive-outline" onClick={() => setRetry((value) => value + 1)}>
                <RotateCcw className="size-ext-16" aria-hidden="true" /> Reload
              </Button>
            </div>
          ) : (searchPending || loading) && events.length === 0 ? (
            <ListSkeleton />
          ) : (
            <>
              <div className="mb-4 ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2 text-sm text-text-muted">
                <p role="status" className="ui-m-0">
                  {visibleEvents.length.toLocaleString('en-US')} {visibleEvents.length === 1 ? 'event' : 'events'} loaded
                </p>
                {showPersonalization && user ? (
                  <Link
                    to={`${ACCOUNT_PATHS.profile}#${promptForInterests ? 'technical-interests' : 'personalization'}`}
                    className="inline-flex min-h-9 items-center rounded-sm font-medium text-text-strong underline underline-offset-4 focus-visible:outline-hidden focus-visible:shadow-focus"
                  >
                    {promptForInterests ? 'Set interests in Profile' : 'Personalization preferences'}
                  </Link>
                ) : null}
              </div>
              {visibleEvents.length === 0 ? (
                <div role="status" aria-live="polite" className="rounded-md border border-solid border-border-hairline bg-surface-base p-5 shadow-card">
                  <h2 className="ui-m-0 text-lg font-semibold leading-heading text-text-strong">
                    {hasFilters ? 'No matching events' : 'No events yet'}
                  </h2>
                  <p className="ui-m-0 ui-mt-2 ui-mb-ext-16 text-sm text-text-muted">
                    {hasMorePages
                      ? 'No matches among the events loaded so far. Load more to keep looking.'
                      : hasFilters ? 'Use Reset filters to see all events.' : 'New meetings will appear here.'}
                  </p>
                </div>
              ) : (
                <DateGroupedEventList
                  events={visibleEvents}
                  headingLevel={2}
                  sortDirection="upcoming-first"
                  discovery
                  recommendationReasons={recommendationReasons}
                />
              )}
              {hasMorePages ? (
                <div className="grid place-items-center pt-7">
                  <Button loading={loading} onClick={() => updateParams({ page: String(loadedPages + 1) })}>Load more events</Button>
                </div>
              ) : null}
            </>
          )}
        </div>
      </div>
      <CalendarSubscribeDialog
        open={subscribeDialogOpen}
        onClose={() => setSubscribeDialogOpen(false)}
        title="Subscribe to events calendar"
        calendarName={feedCalendarName}
        feedUrl={publicFeedUrl}
        allowAlarmQuery
      />
    </div>
  );
}
