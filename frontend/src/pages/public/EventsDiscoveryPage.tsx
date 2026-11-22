import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useLocation, useSearchParams } from 'react-router-dom';
import { Calendar as CalendarIcon, LayoutGrid, Search } from 'lucide-react';
import { EventCard } from '../../components/events/EventCard';
import { ChunkErrorBoundary } from '../../components/layout/ChunkErrorBoundary';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { Alert } from '../../components/ui/Alert';
import { Pagination } from '../../components/ui/Pagination';
import { Card } from '../../components/ui/Card';
import { apiFetch } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import {
  MAX_CALENDAR_SEARCH_LENGTH,
  MIN_CALENDAR_SEARCH_LENGTH,
  normalizeCalendarSearchQuery,
  readCalendarUrl,
  writeCalendarUrl,
  type CalendarPeriod,
  type CalendarUrlState,
  type PublicEventStatus,
} from '../../lib/eventCalendar';
import { hasMinSearchTermLength } from '../../lib/search';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { useI18n } from '../../i18n/I18nContext';
import type { EventSummaryView, ListResponse, LocationType } from '../../types/api';

const EventsCalendar = lazy(() =>
  import('../../components/events/EventsCalendar').then((module) => ({
    default: module.EventsCalendar,
  })),
);

const VALID_PUBLIC_STATUSES = new Set<string>(['published', 'completed', 'cancelled', 'all']);

function capSearchInput(raw: string): string {
  return Array.from(raw).slice(0, MAX_CALENDAR_SEARCH_LENGTH).join('');
}

export function EventsDiscoveryPage() {
  const { t } = useI18n();
  const location = useLocation();
  const [searchParams, setSearchParams] = useSearchParams();

  const urlState = useMemo(() => readCalendarUrl(searchParams, new Date()), [searchParams]);
  const sort = searchParams.get('sort') || 'starts_at';
  const page = Math.max(1, Number(searchParams.get('page') || '1') || 1);
  const navKey = `${location.key}:${searchParams.toString()}`;

  const [searchInput, setSearchInput] = useState(urlState.q);
  const [syncedNavKey, setSyncedNavKey] = useState(navKey);
  const [result, setResult] = useState<ListResponse<EventSummaryView> | null>(null);
  const [loading, setLoading] = useState(true);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  const debounceTimerRef = useRef<number | null>(null);
  const searchParamsRef = useRef(searchParams);
  const urlStateRef = useRef(urlState);

  useEffect(() => {
    searchParamsRef.current = searchParams;
    urlStateRef.current = urlState;
  }, [searchParams, urlState]);

  const clearDebounceTimer = useCallback(() => {
    if (debounceTimerRef.current !== null) {
      window.clearTimeout(debounceTimerRef.current);
      debounceTimerRef.current = null;
    }
  }, []);

  // Synchronize searchInput whenever router history or URL search params change (e.g. Back/Forward or Reset).
  if (navKey !== syncedNavKey) {
    setSyncedNavKey(navKey);
    setSearchInput(urlState.q);
  }

  useEffect(() => {
    clearDebounceTimer();
  }, [navKey, clearDebounceTimer]);

  useEffect(() => () => clearDebounceTimer(), [clearDebounceTimer]);

  // Normalize conflicting direct URLs (e.g. status=cancelled with period!=all) without adding history.
  useEffect(() => {
    if (urlState.view !== 'calendar') return;
    const rawPeriod = searchParams.get('period');
    if (urlState.status === 'cancelled' && rawPeriod && rawPeriod !== 'all') {
      setSearchParams(writeCalendarUrl(searchParams, urlState), { replace: true });
    }
  }, [searchParams, setSearchParams, urlState]);

  // Cards mode fetcher: stops and aborts when Calendar mode is active.
  useEffect(() => {
    if (urlState.view === 'calendar') {
      return undefined;
    }

    const controller = new AbortController();
    const query: Record<string, string | number | undefined> = {
      status: urlState.status,
      sort,
      page,
      page_size: 12,
    };
    if (urlState.locationType) {
      query.location_type = urlState.locationType;
    }
    if (hasMinSearchTermLength(urlState.q, MIN_CALENDAR_SEARCH_LENGTH)) {
      query.q = urlState.q;
    }

    Promise.resolve()
      .then(() => {
        if (controller.signal.aborted) return null;
        setLoading(true);
        setErrorMsg(null);
        return apiFetch<ListResponse<EventSummaryView>>('/api/v1/events', {
          query,
          signal: controller.signal,
        });
      })
      .then((res) => {
        if (res && !controller.signal.aborted) setResult(res);
      })
      .catch((err) => {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (!controller.signal.aborted) setErrorMsg(getFriendlyErrorMessage(err));
      })
      .finally(() => {
        if (!controller.signal.aborted) setLoading(false);
      });

    return () => controller.abort();
  }, [urlState.view, urlState.status, urlState.locationType, urlState.q, sort, page]);

  const calendarFilters = useMemo(
    () => ({
      status: urlState.status,
      locationType: urlState.locationType,
      q: urlState.q,
    }),
    [urlState.status, urlState.locationType, urlState.q],
  );

  const commitUrlState = useCallback(
    (nextState: CalendarUrlState, options?: { resetPage?: boolean; replace?: boolean }) => {
      const next = writeCalendarUrl(searchParamsRef.current, nextState);
      if (options?.resetPage && nextState.view === 'cards') {
        next.set('page', '1');
      }
      setSearchParams(next, options?.replace ? { replace: true } : undefined);
    },
    [setSearchParams],
  );

  const handleSearchChange = (rawValue: string) => {
    const capped = capSearchInput(rawValue);
    setSearchInput(capped);
    clearDebounceTimer();

    debounceTimerRef.current = window.setTimeout(() => {
      debounceTimerRef.current = null;
      const normalized = normalizeCalendarSearchQuery(capped);
      const currentState = urlStateRef.current;
      if (normalized === currentState.q) return;

      if (
        hasMinSearchTermLength(normalized, MIN_CALENDAR_SEARCH_LENGTH) ||
        normalized.length === 0
      ) {
        commitUrlState(
          { ...currentState, q: normalized },
          { resetPage: true, replace: true },
        );
      }
    }, 300);
  };

  const handleViewSwitch = (nextView: CalendarUrlState['view']) => {
    if (nextView === urlState.view) return;
    clearDebounceTimer();

    if (nextView === 'calendar') {
      const rawStatus = searchParams.get('status');
      const hasValidExplicitStatus = rawStatus !== null && VALID_PUBLIC_STATUSES.has(rawStatus);
      const nextStatus: PublicEventStatus = hasValidExplicitStatus ? urlState.status : 'all';
      const nextPeriod: CalendarPeriod = nextStatus === 'cancelled' ? 'all' : urlState.period;
      commitUrlState({
        ...urlState,
        view: 'calendar',
        status: nextStatus,
        period: nextPeriod,
      });
      return;
    }

    commitUrlState({
      ...urlState,
      view: 'cards',
    });
  };

  const handleStatusChange = (nextStatus: PublicEventStatus) => {
    commitUrlState(
      {
        ...urlState,
        status: nextStatus,
        period: nextStatus === 'cancelled' ? 'all' : urlState.period,
      },
      { resetPage: true },
    );
  };

  const handleLocationChange = (nextLocation: '' | LocationType) => {
    commitUrlState(
      {
        ...urlState,
        locationType: nextLocation,
      },
      { resetPage: true },
    );
  };

  const handlePeriodChange = (nextPeriod: CalendarPeriod) => {
    commitUrlState({
      ...urlState,
      period: urlState.status === 'cancelled' ? 'all' : nextPeriod,
    });
  };

  const handleSortChange = (nextSort: string) => {
    const next = new URLSearchParams(searchParams);
    next.set('sort', nextSort);
    next.set('page', '1');
    setSearchParams(next);
  };

  const handlePageChange = (nextPage: number) => {
    const next = new URLSearchParams(searchParams);
    next.set('page', String(nextPage));
    setSearchParams(next);
  };

  const handleMonthChange = useCallback(
    (nextMonth: string) => {
      if (nextMonth === urlStateRef.current.month) return;
      commitUrlState({
        ...urlStateRef.current,
        view: 'calendar',
        month: nextMonth,
      });
    },
    [commitUrlState],
  );

  const handleResetCalendarFilters = useCallback(() => {
    clearDebounceTimer();
    setSearchInput('');
    commitUrlState({
      ...urlStateRef.current,
      view: 'calendar',
      status: 'all',
      period: 'all',
      locationType: '',
      q: '',
    });
  }, [clearDebounceTimer, commitUrlState]);

  const isCalendarMode = urlState.view === 'calendar';
  const isCancelledFilter = urlState.status === 'cancelled';

  useDocumentTitle(isCalendarMode ? t('routes.eventsCalendar') : t('routes.eventsDiscovery'));

  return (
    <div>
      <div className="page-header">
        <div>
          <h1 className="page-title">{t('pub.discovery.title')}</h1>
          <p className="page-subtitle">
            {t('pub.discovery.subtitle')}
          </p>
        </div>

        <div className="tabs" role="group" aria-label={t('pub.discovery.viewModeAria')}>
          <button
            type="button"
            className={`tab-btn flex items-center gap-2 ${!isCalendarMode ? 'active' : ''}`}
            aria-pressed={!isCalendarMode}
            onClick={() => handleViewSwitch('cards')}
          >
            <LayoutGrid size={14} aria-hidden="true" />
            <span>{t('pub.discovery.viewCards')}</span>
          </button>
          <button
            type="button"
            className={`tab-btn flex items-center gap-2 ${isCalendarMode ? 'active' : ''}`}
            aria-pressed={isCalendarMode}
            onClick={() => handleViewSwitch('calendar')}
          >
            <CalendarIcon size={14} aria-hidden="true" />
            <span>{t('pub.discovery.viewCalendar')}</span>
          </button>
        </div>
      </div>

      <Card compact className="mb-4">
        <div className="flex flex-wrap items-center gap-3">
          <div className="search-field-wrap">
            <Search size={15} className="search-field-icon" aria-hidden="true" />
            <input
              type="search"
              aria-label={t('pub.discovery.searchAria')}
              className="input input-with-search-icon"
              maxLength={MAX_CALENDAR_SEARCH_LENGTH}
              autoCorrect="off"
              autoCapitalize="none"
              spellCheck={false}
              placeholder={t('pub.discovery.searchPlaceholder')}
              value={searchInput}
              onChange={(e) => handleSearchChange(e.target.value)}
            />
          </div>

          <select
            aria-label={t('pub.discovery.statusAria')}
            className="select select-min-160"
            value={urlState.status}
            onChange={(e) => handleStatusChange(e.target.value as PublicEventStatus)}
          >
            <option value="all">{t('pub.discovery.statusAll')}</option>
            <option value="published">{t('pub.discovery.statusPublished')}</option>
            <option value="completed">{t('pub.discovery.statusCompleted')}</option>
            <option value="cancelled">{t('pub.discovery.statusCancelled')}</option>
          </select>

          <select
            aria-label={t('pub.discovery.locationAria')}
            className="select select-min-160"
            value={urlState.locationType}
            onChange={(e) => handleLocationChange(e.target.value as '' | LocationType)}
          >
            <option value="">{t('pub.discovery.locationAll')}</option>
            <option value="in_person">{t('format.locationType.in_person')}</option>
            <option value="online">{t('format.locationType.online')}</option>
            <option value="hybrid">{t('format.locationType.hybrid')}</option>
          </select>

          {isCalendarMode ? (
            <select
              aria-label={t('pub.discovery.periodAria')}
              aria-describedby="calendar-period-hint"
              className="select select-min-170"
              value={urlState.period}
              disabled={isCancelledFilter}
              onChange={(e) => handlePeriodChange(e.target.value as CalendarPeriod)}
            >
              <option value="all">{t('pub.discovery.periodAll')}</option>
              <option value="upcoming">{t('pub.discovery.periodUpcoming')}</option>
              <option value="ongoing">{t('pub.discovery.periodOngoing')}</option>
              <option value="past">{t('pub.discovery.periodPast')}</option>
            </select>
          ) : (
            <select
              aria-label={t('pub.discovery.sortAria')}
              className="select select-min-170"
              value={sort}
              onChange={(e) => handleSortChange(e.target.value)}
            >
              <option value="starts_at">{t('pub.discovery.sortNearest')}</option>
              <option value="-starts_at">{t('pub.discovery.sortLatest')}</option>
              <option value="-published_at">{t('pub.discovery.sortNewestPublished')}</option>
            </select>
          )}
        </div>

        {isCalendarMode ? (
          <p id="calendar-period-hint" className="field-hint mt-2 mb-0">
            {isCancelledFilter
              ? t('pub.discovery.calendarHintCancelled')
              : t('pub.discovery.calendarHintNormal')}
          </p>
        ) : null}
      </Card>

      {isCalendarMode ? (
        <ChunkErrorBoundary resetKey={`${location.pathname}${location.search}`}>
          <Suspense fallback={<LoadingState label={t('pub.discovery.loadingCalendar')} />}>
            <EventsCalendar
              month={urlState.month}
              period={urlState.period}
              filters={calendarFilters}
              onMonthChange={handleMonthChange}
              onResetFilters={handleResetCalendarFilters}
            />
          </Suspense>
        </ChunkErrorBoundary>
      ) : (
        <>
          {errorMsg ? (
            <Alert tone="destructive" className="mb-4">
              {errorMsg}
            </Alert>
          ) : null}

          {loading && !result ? (
            <LoadingState label={t('pub.discovery.loadingEvents')} />
          ) : !result || result.data.length === 0 ? (
            <EmptyState
              title={t('pub.discovery.emptyTitle')}
              description={t('pub.discovery.emptyDesc')}
            />
          ) : (
            <>
              <div className="grid-3">
                {result.data.map((ev) => (
                  <EventCard key={ev.id} event={ev} to={`/events/${ev.id}`} />
                ))}
              </div>
              <Pagination meta={result.meta} onPageChange={handlePageChange} />
            </>
          )}
        </>
      )}
    </div>
  );
}
