import { lazy, Suspense, useEffect, useMemo, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { CalendarDays, List, RotateCcw, Search } from 'lucide-react';
import { apiFetch } from '@/lib/api';
import type { EventSummaryView, ListResponse, LocationType } from '@/types/api';
import { Input } from '@/components/ui/Input';
import { Button } from '@/components/ui/Button';
import { DateGroupedEventList } from '@/components/events/DateGroupedEventList';
import { QuickFilterBar, type QuickFilter } from '@/components/events/QuickFilterBar';

const EventsCalendar = lazy(() =>
  import('@/components/events/EventsCalendar').then((module) => ({ default: module.EventsCalendar })),
);

type DiscoveryTab = 'upcoming' | 'cfp' | 'past';
type DiscoveryView = 'list' | 'calendar';

const tabs: Array<{ value: DiscoveryTab; label: string }> = [
  { value: 'upcoming', label: 'Upcoming' },
  { value: 'cfp', label: 'CFP open' },
  { value: 'past', label: 'Past events' },
];

function parseTab(searchParams: URLSearchParams): DiscoveryTab {
  const tab = searchParams.get('tab');
  if (tab === 'cfp' || tab === 'past') return tab;
  if (searchParams.get('status') === 'cancelled' || searchParams.get('status') === 'completed') return 'past';
  return 'upcoming';
}

function monthNow(): string {
  const now = new Date();
  return `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}`;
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
  const [searchParams, setSearchParams] = useSearchParams();
  const tab = parseTab(searchParams);
  const view: DiscoveryView = searchParams.get('view') === 'calendar' ? 'calendar' : 'list';
  const month = searchParams.get('month') || monthNow();
  const page = Math.max(1, Number(searchParams.get('page') || '1') || 1);
  const search = searchParams.get('q') || '';
  const locationFilter = (['in_person', 'online', 'hybrid'] as const).includes(searchParams.get('location_type') as LocationType)
    ? searchParams.get('location_type') as LocationType
    : '';
  const availableOnly = searchParams.get('available') === '1';
  const filters: QuickFilter[] = [
    ...(locationFilter ? [locationFilter] : []),
    ...(availableOnly ? ['available' as const] : []),
  ];

  const [events, setEvents] = useState<EventSummaryView[]>([]);
  const [meta, setMeta] = useState<ListResponse<EventSummaryView>['meta'] | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState(false);
  const [retry, setRetry] = useState(0);
  const [nowMs] = useState(() => Date.now());

  useEffect(() => {
    if (view === 'calendar') return;
    const controller = new AbortController();
    const apiStatus = tab === 'past' ? 'all' : 'published';
    Promise.resolve()
      .then(() => {
        if (controller.signal.aborted) return null;
        setLoading(true);
        setError(false);
        return Promise.all(Array.from({ length: page }, (_, index) =>
          apiFetch<ListResponse<EventSummaryView>>('/api/v1/events', {
            query: {
              status: apiStatus,
              page: index + 1,
              page_size: 100,
              sort: tab === 'past' ? '-starts_at' : 'starts_at',
            },
            signal: controller.signal,
          }),
        ));
      })
      .then((responses) => {
        if (!responses || controller.signal.aborted) return;
        setEvents(responses.flatMap((response) => response.data));
        setMeta(responses.at(-1)?.meta ?? null);
      })
      .catch((reason: unknown) => {
        if (!(reason instanceof DOMException && reason.name === 'AbortError')) setError(true);
      })
      .finally(() => {
        if (!controller.signal.aborted) setLoading(false);
      });
    return () => controller.abort();
  }, [page, retry, tab, view]);

  const visibleEvents = useMemo(() => {
    const query = search.trim().toLocaleLowerCase('vi-VN');
    return events.filter((event) => {
      const endsAt = new Date(event.ends_at).getTime();
      if (tab === 'past' && event.status !== 'cancelled' && (Number.isNaN(endsAt) || endsAt >= nowMs)) return false;
      if (tab !== 'past' && event.status === 'cancelled') return false;
      if (tab === 'cfp' && !event.speaker_application_window.is_open) return false;
      if (locationFilter && event.location.type !== locationFilter) return false;
      if (availableOnly && event.seats_remaining <= 0) return false;
      if (!query) return true;
      const searchable = [event.title, event.location.venue_name, event.location.venue_address]
        .filter(Boolean)
        .join(' ')
        .toLocaleLowerCase('vi-VN');
      return searchable.includes(query);
    });
  }, [availableOnly, events, locationFilter, nowMs, search, tab]);

  const updateParams = (
    updates: Record<string, string | null>,
    options: { replace?: boolean; resetPage?: boolean } = {},
  ) => {
    const next = new URLSearchParams(searchParams);
    Object.entries(updates).forEach(([key, value]) => value ? next.set(key, value) : next.delete(key));
    if (options.resetPage) next.delete('page');
    setSearchParams(next, { replace: options.replace });
  };

  const changeTab = (nextTab: DiscoveryTab) => {
    updateParams({
      tab: nextTab === 'upcoming' ? null : nextTab,
      status: null,
    }, { resetPage: true });
  };

  const clearFilters = () => updateParams({ q: null, location_type: null, available: null }, { resetPage: true });

  const toggleFilter = (filter: QuickFilter) => {
    if (filter === 'available') {
      updateParams({ available: availableOnly ? null : '1' }, { resetPage: true });
      return;
    }
    updateParams({ location_type: locationFilter === filter ? null : filter }, { resetPage: true });
  };

  const hasFilters = search.trim().length > 0 || filters.length > 0;
  const calendarStatus = tab === 'past' ? 'all' : 'published';

  return (
    <div className="grid min-w-0 grid-cols-4 ui-gap-4 md:grid-cols-8 lg:grid-cols-12">
      <div className="col-span-4 min-w-0 md:col-span-8 lg:col-span-12">
        <header className="border-0 border-b border-solid border-border-hairline pb-7 md:pb-8">
          <p className="ui-m-0 font-mono text-xs font-medium uppercase tracking-heading text-text-muted">Community calendar</p>
          <h1 className="ui-m-0 pt-3 text-balance text-2xl font-semibold leading-(--typography-heading-lg-line-height) tracking-(--typography-heading-lg-letter-spacing) text-text-strong sm:text-5xl sm:leading-(--typography-display-lg-line-height) sm:tracking-(--typography-display-lg-letter-spacing)">
            Discover events
          </h1>
          <p className="ui-m-0 pt-4 text-base leading-body-md text-text-muted text-pretty">
            Find a date that works, compare event formats, and open event details from one calendar.
          </p>
        </header>

        <div className="ui-flex ui-flex-col ui-gap-4 pt-7 md:pt-8">
          <div className="grid min-w-0 grid-cols-1 ui-gap-3 lg:grid-cols-2">
            <div className="ui-flex min-w-0 overflow-x-auto pb-1" role="group" aria-label="Event groups">
              {tabs.map((item) => (
                <Button
                  key={item.value}
                  variant={tab === item.value ? 'primary' : 'secondary'}
                  aria-pressed={tab === item.value}
                  onClick={() => changeTab(item.value)}
                  className="min-h-ext-48 shrink-0"
                >
                  {item.label}
                </Button>
              ))}
            </div>
            <div className="ui-flex shrink-0 lg:justify-self-end" role="group" aria-label="View mode">
              <Button className="min-h-ext-48" variant={view === 'list' ? 'primary' : 'secondary'} aria-pressed={view === 'list'} onClick={() => updateParams({ view: null })}>
                <List className="size-ext-16" aria-hidden="true" /> List
              </Button>
              <Button className="min-h-ext-48" variant={view === 'calendar' ? 'primary' : 'secondary'} aria-pressed={view === 'calendar'} onClick={() => updateParams({ view: 'calendar' })}>
                <CalendarDays className="size-ext-16" aria-hidden="true" /> Calendar
              </Button>
            </div>
          </div>

          {view === 'list' && !error ? (
            <>
              <div className="grid min-w-0 grid-cols-4 ui-gap-3 md:grid-cols-8">
                <label className="col-span-4 min-w-0 md:col-span-8 lg:col-span-4">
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
                <div className="col-span-4 min-w-0 md:col-span-8 lg:col-span-4">
                  <QuickFilterBar active={filters} onToggle={toggleFilter} />
                </div>
              </div>
              <p className="ui-m-0 text-xs text-text-muted">Search and filters apply to loaded events.</p>
            </>
          ) : null}
        </div>

        <div className="min-w-0 pt-7 md:pt-8">
          {view === 'calendar' ? (
            <Suspense fallback={<ListSkeleton />}>
              <EventsCalendar
                month={month}
                period={tab === 'past' ? 'past' : 'upcoming'}
                filters={{ status: calendarStatus, locationType: '', q: '' }}
                cfpOnly={tab === 'cfp'}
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
          ) : loading && events.length === 0 ? (
            <ListSkeleton />
          ) : visibleEvents.length === 0 ? (
            <div role="status" aria-live="polite" className="rounded-md border border-solid border-border-hairline bg-surface-base p-5 shadow-card">
              <h2 className="ui-m-0 text-lg font-semibold leading-heading text-text-strong">
                {hasFilters ? 'No matching events.' : tab === 'past' ? 'No past events yet.' : 'No upcoming events yet.'}
              </h2>
              <p className="ui-m-0 ui-mt-2 ui-mb-ext-16 text-sm text-text-muted">
                {hasFilters ? 'Clear the filters to see all events.' : tab === 'past' ? 'Check back later to view event history.' : 'You can browse past events.'}
              </p>
              {hasFilters ? (
                <Button variant="outline" onClick={clearFilters}>Clear filters</Button>
              ) : tab === 'past' ? (
                <Button variant="outline" onClick={() => changeTab('upcoming')}>View upcoming events</Button>
              ) : (
                <Button variant="outline" onClick={() => changeTab('past')}>View past events</Button>
              )}
            </div>
          ) : (
            <>
              <p role="status" aria-live="polite" className="ui-m-0 ui-mb-ext-16 text-xs text-text-muted">
                Showing {visibleEvents.length.toLocaleString('vi-VN')} loaded events.
              </p>
              <DateGroupedEventList
                events={visibleEvents}
                headingLevel={2}
                sortDirection={tab === 'past' ? 'descending' : 'ascending'}
              />
              {meta && meta.page < meta.total_pages ? (
                <div className="grid place-items-center pt-7">
                  <Button loading={loading} onClick={() => updateParams({ page: String(page + 1) })}>Load more events</Button>
                </div>
              ) : null}
            </>
          )}
        </div>
      </div>
    </div>
  );
}
