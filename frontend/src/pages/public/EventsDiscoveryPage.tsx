import { lazy, Suspense, useEffect, useMemo, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { CalendarDays, CalendarPlus, List, RotateCcw, Search } from 'lucide-react';
import { apiFetch, buildPublicCalendarFeedUrl } from '@/lib/api';
import { eventDateKey } from '@/lib/eventFormat';
import { useDocumentTitle } from '@/lib/useDocumentTitle';
import type { EventSeriesSummaryView, EventSummaryView, ListResponse, LocationType } from '@/types/api';
import { Input } from '@/components/ui/Input';
import { Button } from '@/components/ui/Button';
import { Checkbox } from '@/components/ui/Checkbox';
import { NativeSelect } from '@/components/ui/NativeSelect';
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

function monthNow(): string {
  const now = new Date();
  return monthKey(now.getFullYear(), now.getMonth());
}

const monthLabel = new Intl.DateTimeFormat('en-US', { month: 'long', year: 'numeric', timeZone: 'UTC' });

function monthOptions(selected: string): Array<{ value: string; label: string }> {
  const now = new Date();
  const keys = new Set<string>();
  for (let offset = MONTHS_AHEAD; offset >= -MONTHS_BACK; offset -= 1) keys.add(monthKey(now.getFullYear(), now.getMonth() + offset));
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
  const [searchParams, setSearchParams] = useSearchParams();
  const view: DiscoveryView = searchParams.get('view') === 'calendar' ? 'calendar' : 'list';
  useDocumentTitle(view === 'calendar' ? 'Event calendar' : 'Browse events');
  const month = parseMonth(searchParams);
  const page = Math.max(1, Number(searchParams.get('page') || '1') || 1);
  const search = searchParams.get('q') || '';
  const locationFilter = (['in_person', 'online', 'hybrid'] as const).includes(searchParams.get('location_type') as LocationType)
    ? searchParams.get('location_type') as LocationType
    : '';
  const availableOnly = searchParams.get('available') === '1';
  const cfpOnly = searchParams.get('cfp') === '1' || searchParams.get('tab') === 'cfp';
  const seriesFilter = searchParams.get('series') || '';
  const tagFilter = searchParams.get('tag') || '';

  const [events, setEvents] = useState<EventSummaryView[]>([]);
  const [meta, setMeta] = useState<ListResponse<EventSummaryView>['meta'] | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState(false);
  const [retry, setRetry] = useState(0);
  const [feedCopied, setFeedCopied] = useState(false);

  useEffect(() => {
    if (view === 'calendar') return;
    const controller = new AbortController();
    Promise.resolve()
      .then(() => {
        if (controller.signal.aborted) return null;
        setLoading(true);
        setError(false);
        return Promise.all(Array.from({ length: page }, (_, index) =>
          apiFetch<ListResponse<EventSummaryView>>('/api/v1/events', {
            query: {
              status: 'all',
              page: index + 1,
              page_size: 100,
              sort: '-starts_at',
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
  }, [page, retry, view]);

  const seriesOptions = useMemo(() => {
    const bySlug = new Map<string, EventSeriesSummaryView>();
    for (const ev of events) {
      if (ev.series && !bySlug.has(ev.series.slug)) {
        bySlug.set(ev.series.slug, ev.series);
      }
    }
    return Array.from(bySlug.values()).sort((a, b) => a.title.localeCompare(b.title));
  }, [events]);

  const visibleEvents = useMemo(() => {
    const query = search.trim().toLocaleLowerCase('en-US');
    return events.filter((event) => {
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
      if (!query) return true;
      const searchable = [
        event.title,
        event.location.venue_name,
        event.location.venue_address,
        event.series?.title,
        ...(event.topic_tags ?? []),
      ]
        .filter(Boolean)
        .join(' ')
        .toLocaleLowerCase('en-US');
      return searchable.includes(query);
    });
  }, [availableOnly, cfpOnly, events, locationFilter, month, search, seriesFilter, tagFilter]);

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

  const clearFilters = () => updateParams({ q: null, location_type: null, available: null, cfp: null, month: null, series: null, tag: null }, { resetPage: true });

  const hasFilters =
    search.trim().length > 0 ||
    Boolean(locationFilter) ||
    availableOnly ||
    cfpOnly ||
    Boolean(month) ||
    Boolean(seriesFilter) ||
    Boolean(tagFilter);

  const handleCopyFeedUrl = async () => {
    const relative = buildPublicCalendarFeedUrl({
      series: seriesFilter || undefined,
      tag: tagFilter || undefined,
    });
    const fullUrl =
      typeof window !== 'undefined' && window.location?.origin
        ? `${window.location.origin}${relative}`
        : relative;
    try {
      await navigator.clipboard?.writeText(fullUrl);
      setFeedCopied(true);
      window.setTimeout(() => setFeedCopied(false), 2500);
    } catch {
      window.open(fullUrl, '_blank', 'noopener,noreferrer');
    }
  };
  const calendarMonth = MONTH_PATTERN.test(month) ? month : monthNow();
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
              onClick={() => void handleCopyFeedUrl()}
            >
              <CalendarPlus className="size-ext-16" aria-hidden="true" />
              {feedCopied ? 'Feed URL copied' : 'Subscribe (.ics)'}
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

        {!error ? (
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
            {seriesOptions.length > 0 || seriesFilter ? (
              <label className="ui-flex ui-flex-col ui-gap-1 min-w-0 lg:col-span-2">
                <span className="sr-only">Series</span>
                <NativeSelect
                  className="filter-select min-h-ext-48 ui-w-full"
                  value={seriesFilter}
                  onChange={(event) => updateParams({ series: event.target.value || null }, { resetPage: true })}
                >
                  <option value="">All series</option>
                  {seriesOptions.map((item) => (
                    <option key={item.id} value={item.slug}>{item.title}</option>
                  ))}
                  {seriesFilter && !seriesOptions.some((item) => item.slug === seriesFilter || item.id === seriesFilter) ? (
                    <option value={seriesFilter}>{seriesFilter}</option>
                  ) : null}
                </NativeSelect>
              </label>
            ) : null}
            {tagFilter ? (
              <div className="ui-flex ui-items-center lg:col-span-2">
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={() => updateParams({ tag: null }, { resetPage: true })}
                >
                  Tag: #{tagFilter} ×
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
          ) : loading && events.length === 0 ? (
            <ListSkeleton />
          ) : visibleEvents.length === 0 ? (
            <div role="status" aria-live="polite" className="rounded-md border border-solid border-border-hairline bg-surface-base p-5 shadow-card">
              <h2 className="ui-m-0 text-lg font-semibold leading-heading text-text-strong">
                {hasFilters ? 'No matching events' : 'No events yet'}
              </h2>
              <p className="ui-m-0 ui-mt-2 ui-mb-ext-16 text-sm text-text-muted">
                {hasFilters ? 'Clear the filters to see all events' : 'New meetings will appear here'}
              </p>
              {hasFilters ? <Button variant="outline" onClick={clearFilters}>Clear filters</Button> : null}
            </div>
          ) : (
            <>
              <p role="status" aria-live="polite" className="ui-m-0 ui-mb-ext-16 text-xs text-text-muted">
                Showing {visibleEvents.length.toLocaleString('en-US')} events
              </p>
              <DateGroupedEventList
                events={visibleEvents}
                headingLevel={2}
                sortDirection="upcoming-first"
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
