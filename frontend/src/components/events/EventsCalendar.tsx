import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { Calendar as CalendarIcon, ChevronLeft, ChevronRight, List } from 'lucide-react';
import FullCalendar, {
  type CalendarRef,
  type DatesSetInfo,
  type EventClickInfo,
  type EventDisplayInfo,
  type MoreLinkInfo as MoreLinkRenderInfo,
} from '@fullcalendar/react';
import monarchThemePlugin from '@fullcalendar/react/themes/monarch';
import dayGridPlugin from '@fullcalendar/react/daygrid';
import listPlugin from '@fullcalendar/react/list';
import viLocale from '@fullcalendar/react/locales/vi';
import enGbLocale from '@fullcalendar/react/locales/en-gb';
import '@fullcalendar/react/skeleton.css';
import '@fullcalendar/react/themes/monarch/theme.css';
import './events-calendar.css';
import { useI18n } from '../../i18n/I18nContext';
import type { Locale } from '../../i18n/types';
import {
  DEFAULT_DISPLAY_TIME_ZONE,
  formatDateRange,
  formatLocationLabel,
} from '../../lib/format';
import {
  getCalendarMonth,
  getEventPhase,
  matchesCalendarPeriod,
  toCalendarEvent,
  type CalendarFilters,
  type CalendarPeriod,
  type CalendarRange,
  type EventPhase,
} from '../../lib/eventCalendar';
import { fetchCalendarEvents } from '../../lib/eventCalendarApi';
import { getFriendlyErrorMessage } from '../../lib/errors';
import type { EventSummaryView } from '../../types/api';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { EmptyState, LoadingState } from '../ui/Feedback';

export interface EventsCalendarProps {
  month: string;
  period: CalendarPeriod;
  filters: CalendarFilters;
  onMonthChange: (month: string) => void;
  onResetFilters?: () => void;
}

type DesktopCalendarView = 'dayGridMonth' | 'listMonth';

interface CalendarLoadState {
  requestKey: string | null;
  status: 'loading' | 'loaded' | 'error';
  events: EventSummaryView[];
  errorMessage: string | null;
}

const NARROW_MEDIA_QUERY = '(max-width: 767px)';

function isAbortError(err: unknown): boolean {
  return err instanceof DOMException && err.name === 'AbortError';
}

function formatMonthHeading(month: string, locale: Locale, viFormatter: (m: number, y: number) => string): string {
  const match = /^(\d{4})-(\d{2})$/.exec(month);
  if (!match) return month;
  const year = Number(match[1]);
  const monthNum = Number(match[2]);
  if (locale === 'en') {
    const dt = new Date(Date.UTC(year, monthNum - 1, 1));
    return new Intl.DateTimeFormat('en-GB', {
      month: 'long',
      year: 'numeric',
      timeZone: 'UTC',
    }).format(dt);
  }
  return viFormatter(monthNum, year);
}

function computeNextMonth(month: string): string {
  const match = /^(\d{4})-(\d{2})$/.exec(month);
  if (!match) return month;
  const year = Number(match[1]);
  const m = Number(match[2]);
  if (m === 12) {
    return `${String(year + 1).padStart(4, '0')}-01`;
  }
  return `${String(year).padStart(4, '0')}-${String(m + 1).padStart(2, '0')}`;
}

function isPlainPrimaryClick(jsEvent: MouseEvent): boolean {
  return (
    jsEvent.button === 0 &&
    !jsEvent.metaKey &&
    !jsEvent.ctrlKey &&
    !jsEvent.shiftKey &&
    !jsEvent.altKey
  );
}

export function EventsCalendar({
  month,
  period,
  filters,
  onMonthChange,
  onResetFilters,
}: EventsCalendarProps) {
  const { locale, t } = useI18n();
  const navigate = useNavigate();
  const calendarRef = useRef<CalendarRef>(null);
  const surfaceRef = useRef<HTMLDivElement>(null);

  const [isNarrow, setIsNarrow] = useState(() =>
    typeof window !== 'undefined' && typeof window.matchMedia === 'function'
      ? window.matchMedia(NARROW_MEDIA_QUERY).matches
      : false,
  );
  const [desktopView, setDesktopView] = useState<DesktopCalendarView>('dayGridMonth');
  const [visibleRange, setVisibleRange] = useState<CalendarRange | null>(null);
  const [retryCounter, setRetryCounter] = useState(0);
  const [nowMs, setNowMs] = useState(() => Date.now());
  const [loadState, setLoadState] = useState<CalendarLoadState>({
    requestKey: null,
    status: 'loading',
    events: [],
    errorMessage: null,
  });

  const latestMonthRef = useRef(month);
  const onMonthChangeRef = useRef(onMonthChange);
  const requestGenerationRef = useRef(0);
  const pendingScrollTodayRef = useRef(false);

  useEffect(() => {
    latestMonthRef.current = month;
    onMonthChangeRef.current = onMonthChange;
  }, [month, onMonthChange]);

  const activeView: DesktopCalendarView = isNarrow ? 'listMonth' : desktopView;

  // Responsive breakpoint listener: force agenda on <768px and restore last desktop view when wider.
  useEffect(() => {
    if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return;
    const mql = window.matchMedia(NARROW_MEDIA_QUERY);
    const onChange = (event: MediaQueryListEvent) => {
      setIsNarrow(event.matches);
    };
    mql.addEventListener('change', onChange);
    return () => {
      mql.removeEventListener('change', onChange);
    };
  }, []);

  // Minute-level freshness clock for ongoing/upcoming/past classification while visible.
  useEffect(() => {
    let intervalId: number | null = null;

    const refreshClock = () => {
      setNowMs(Date.now());
    };

    const startInterval = () => {
      if (intervalId !== null) return;
      intervalId = window.setInterval(refreshClock, 60_000);
    };

    const stopInterval = () => {
      if (intervalId === null) return;
      window.clearInterval(intervalId);
      intervalId = null;
    };

    const handleVisibilityChange = () => {
      if (document.visibilityState === 'visible') {
        refreshClock();
        startInterval();
      } else {
        stopInterval();
      }
    };

    const handleFocus = () => {
      refreshClock();
    };

    if (typeof document === 'undefined' || document.visibilityState !== 'hidden') {
      startInterval();
    }
    document.addEventListener('visibilitychange', handleVisibilityChange);
    window.addEventListener('focus', handleFocus);

    return () => {
      stopInterval();
      document.removeEventListener('visibilitychange', handleVisibilityChange);
      window.removeEventListener('focus', handleFocus);
    };
  }, []);

  // Sync external month prop changes (Back/Forward or parent URL updates) to FullCalendar without loops.
  useEffect(() => {
    const api = calendarRef.current?.getApi();
    if (!api) return;
    const currentCalendarMonth = getCalendarMonth(api.view.currentStart);
    if (currentCalendarMonth !== month) {
      api.gotoDate(`${month}-01`);
    }
  }, [month]);

  // Sync responsive/toggle view selection to FullCalendar while preserving the selected month.
  useEffect(() => {
    if (activeView !== 'listMonth') {
      pendingScrollTodayRef.current = false;
    }
    const api = calendarRef.current?.getApi();
    if (!api) return;
    if (api.view.type !== activeView) {
      api.changeView(activeView);
    }
  }, [activeView]);

  const currentRequestKey = visibleRange
    ? `${visibleRange.from}|${visibleRange.to}|${filters.status}|${filters.locationType}|${filters.q}|${retryCounter}`
    : null;

  // Complete-range loader with AbortController + generation protection.
  useEffect(() => {
    if (!visibleRange || !currentRequestKey) return;

    const generation = ++requestGenerationRef.current;
    const controller = new AbortController();

    Promise.resolve()
      .then(() => {
        if (controller.signal.aborted || generation !== requestGenerationRef.current) {
          return null;
        }
        return fetchCalendarEvents(visibleRange, filters, controller.signal);
      })
      .then((fetched) => {
        if (!fetched || controller.signal.aborted || generation !== requestGenerationRef.current) {
          return;
        }
        // Validate projection upfront so malformed timestamps produce a controlled retryable error.
        for (const ev of fetched) {
          toCalendarEvent(ev);
        }
        setLoadState({
          requestKey: currentRequestKey,
          status: 'loaded',
          events: fetched,
          errorMessage: null,
        });
      })
      .catch((err) => {
        if (
          isAbortError(err) ||
          controller.signal.aborted ||
          generation !== requestGenerationRef.current
        ) {
          return;
        }
        setLoadState({
          requestKey: currentRequestKey,
          status: 'error',
          events: [],
          errorMessage: getFriendlyErrorMessage(err),
        });
      });

    return () => {
      controller.abort();
      requestGenerationRef.current += 1;
    };
  }, [visibleRange, currentRequestKey, filters]);

  const isCurrentRequest = currentRequestKey !== null && loadState.requestKey === currentRequestKey;
  const effectiveStatus: CalendarLoadState['status'] = isCurrentRequest
    ? loadState.status
    : 'loading';
  const loadedEvents = useMemo(
    () => (isCurrentRequest && loadState.status === 'loaded' ? loadState.events : []),
    [isCurrentRequest, loadState.status, loadState.events],
  );
  const errorMessage =
    isCurrentRequest && loadState.status === 'error' ? loadState.errorMessage : null;

  const { calendarEvents, eventMetaById } = useMemo(() => {
    if (effectiveStatus !== 'loaded') {
      return {
        calendarEvents: [],
        eventMetaById: new Map<string, { event: EventSummaryView; phase: EventPhase }>(),
      };
    }

    const metaMap = new Map<string, { event: EventSummaryView; phase: EventPhase }>();
    const projected: ReturnType<typeof toCalendarEvent>[] = [];

    for (const ev of loadedEvents) {
      if (!matchesCalendarPeriod(ev, period, nowMs)) continue;
      const phase = getEventPhase(ev, nowMs);
      metaMap.set(ev.id, { event: ev, phase });
      projected.push(toCalendarEvent(ev));
    }

    return { calendarEvents: projected, eventMetaById: metaMap };
  }, [effectiveStatus, loadedEvents, period, nowMs]);

  const scrollAgendaToTodayIfNeeded = useCallback(() => {
    if (!pendingScrollTodayRef.current || activeView !== 'listMonth' || effectiveStatus !== 'loaded') {
      return;
    }
    const container = surfaceRef.current;
    if (!container) return;
    const todayHeader = container.querySelector<HTMLElement>('[aria-current="date"]');
    if (!todayHeader) return;
    pendingScrollTodayRef.current = false;
    if (typeof todayHeader.scrollIntoView === 'function') {
      const reducedMotion =
        typeof window !== 'undefined' &&
        typeof window.matchMedia === 'function' &&
        window.matchMedia('(prefers-reduced-motion: reduce)').matches;
      todayHeader.scrollIntoView({
        block: 'nearest',
        behavior: reducedMotion ? 'auto' : 'smooth',
      });
    }
  }, [activeView, effectiveStatus]);

  useEffect(() => {
    if (effectiveStatus === 'loaded') {
      const rafId = window.requestAnimationFrame(scrollAgendaToTodayIfNeeded);
      return () => window.cancelAnimationFrame(rafId);
    }
    return undefined;
  }, [effectiveStatus, calendarEvents, scrollAgendaToTodayIfNeeded]);

  const handleDatesSet = useCallback((info: DatesSetInfo) => {
    const viewMonth = getCalendarMonth(info.view.currentStart);
    if (viewMonth !== latestMonthRef.current) {
      onMonthChangeRef.current(viewMonth);
    }
    setVisibleRange((prev) =>
      prev && prev.from === info.startStr && prev.to === info.endStr
        ? prev
        : { from: info.startStr, to: info.endStr },
    );
  }, []);

  const handleEventClick = useCallback(
    (info: EventClickInfo) => {
      if (!info.event.url) return;
      if (isPlainPrimaryClick(info.jsEvent)) {
        info.jsEvent.preventDefault();
        navigate(info.event.url);
      }
    },
    [navigate],
  );

  const handlePrev = () => {
    pendingScrollTodayRef.current = false;
    calendarRef.current?.getApi().prev();
  };

  const handleNext = () => {
    pendingScrollTodayRef.current = false;
    const api = calendarRef.current?.getApi();
    if (api) {
      api.next();
      return;
    }
    onMonthChange(computeNextMonth(month));
  };

  const handleToday = () => {
    pendingScrollTodayRef.current = activeView === 'listMonth';
    calendarRef.current?.getApi().today();
    if (activeView === 'listMonth') {
      window.requestAnimationFrame(scrollAgendaToTodayIfNeeded);
    }
  };

  const handleRetry = () => {
    setRetryCounter((count) => count + 1);
  };

  const phaseLabels = useMemo<Record<EventPhase, string>>(
    () => ({
      upcoming: t('pub.calendar.phaseUpcoming'),
      ongoing: t('pub.calendar.phaseOngoing'),
      past: t('pub.calendar.phasePast'),
      cancelled: t('pub.calendar.phaseCancelled'),
    }),
    [t],
  );

  const renderEventContent = useCallback(
    (info: EventDisplayInfo) => {
      const meta = eventMetaById.get(info.event.id);
      const phase = meta?.phase ?? 'upcoming';
      const isListView = info.view.type === 'listMonth';

      if (isListView && meta) {
        return (
          <div className={`events-cal-event events-cal-event--list events-cal-event--${phase}`}>
            <div className="events-cal-event-header">
              <span className="events-cal-time tabular-nums">
                {formatDateRange(meta.event.starts_at, meta.event.ends_at)}
              </span>
              <span className="events-cal-phase-pill">{phaseLabels[phase]}</span>
            </div>
            <div className="events-cal-title">{info.event.title}</div>
            <div className="events-cal-location">{formatLocationLabel(meta.event.location)}</div>
          </div>
        );
      }

      return (
        <div className={`events-cal-event events-cal-event--${phase}`}>
          <div className="events-cal-event-header">
            {info.timeText ? (
              <span className="events-cal-time tabular-nums">{info.timeText}</span>
            ) : null}
            <span className="events-cal-phase-pill">{phaseLabels[phase]}</span>
          </div>
          <div className="events-cal-title">{info.event.title}</div>
        </div>
      );
    },
    [eventMetaById, phaseLabels],
  );

  const renderMoreLinkContent = useCallback(
    (info: MoreLinkRenderInfo) => t('pub.calendar.moreEvents', { count: info.num }),
    [t],
  );

  const renderNoEventsContent = useCallback(() => null, []);

  const isEmptyLoaded = effectiveStatus === 'loaded' && calendarEvents.length === 0;
  const hideSurfaceBody = effectiveStatus === 'error' || (isEmptyLoaded && activeView === 'listMonth');

  return (
    <section className="events-calendar-shell" aria-label={t('pub.calendar.sectionAria')}>
      <div className="events-cal-toolbar" role="toolbar" aria-label={t('pub.calendar.toolbarAria')}>
        <div className="events-cal-toolbar-group">
          <Button
            variant="outline"
            size="sm"
            className="events-cal-toolbar-btn"
            aria-label={t('pub.calendar.prevAria')}
            onClick={handlePrev}
          >
            <ChevronLeft size={16} aria-hidden="true" />
            <span className="hide-mobile">{t('pub.calendar.prevShort')}</span>
          </Button>
          <Button
            variant="outline"
            size="sm"
            className="events-cal-toolbar-btn"
            aria-label={t('pub.calendar.nextAria')}
            onClick={handleNext}
          >
            <span className="hide-mobile">{t('pub.calendar.nextShort')}</span>
            <ChevronRight size={16} aria-hidden="true" />
          </Button>
          <Button
            variant="secondary"
            size="sm"
            className="events-cal-toolbar-btn"
            onClick={handleToday}
          >
            {t('pub.calendar.today')}
          </Button>
        </div>

        <h2 className="events-cal-heading">
          {formatMonthHeading(month, locale, (m, y) =>
            t('pub.calendar.monthHeading', { month: m, year: y }),
          )}
        </h2>

        {!isNarrow ? (
          <div className="events-cal-subview-switch" role="group" aria-label={t('pub.calendar.viewSwitchAria')}>
            <button
              type="button"
              className="events-cal-subview-btn"
              aria-pressed={desktopView === 'dayGridMonth'}
              onClick={() => setDesktopView('dayGridMonth')}
            >
              <CalendarIcon size={14} aria-hidden="true" />
              <span>{t('pub.calendar.monthView')}</span>
            </button>
            <button
              type="button"
              className="events-cal-subview-btn"
              aria-pressed={desktopView === 'listMonth'}
              onClick={() => setDesktopView('listMonth')}
            >
              <List size={14} aria-hidden="true" />
              <span>{t('pub.calendar.listView')}</span>
            </button>
          </div>
        ) : null}
      </div>

      {effectiveStatus === 'loading' ? <LoadingState label={t('pub.calendar.loading')} /> : null}

      {effectiveStatus === 'error' && errorMessage ? (
        <Alert
          tone="destructive"
          title={t('pub.calendar.loadErrorTitle')}
          action={
            <Button variant="outline" size="sm" onClick={handleRetry}>
              {t('common.retry')}
            </Button>
          }
        >
          {errorMessage}
        </Alert>
      ) : null}

      {isEmptyLoaded ? (
        <EmptyState
          title={t('pub.calendar.emptyTitle')}
          description={t('pub.calendar.emptyDesc')}
          action={
            <div className="flex flex-wrap items-center gap-2">
              {onResetFilters ? (
                <Button variant="secondary" size="sm" onClick={onResetFilters}>
                  {t('pub.calendar.resetFilters')}
                </Button>
              ) : null}
              <Button variant="outline" size="sm" onClick={handleNext}>
                {t('pub.calendar.nextMonthBtn')}
              </Button>
            </div>
          }
        />
      ) : null}

      <div
        ref={surfaceRef}
        className="events-cal-surface"
        hidden={hideSurfaceBody}
        aria-busy={effectiveStatus === 'loading' || undefined}
      >
        <FullCalendar
          ref={calendarRef}
          plugins={[monarchThemePlugin, dayGridPlugin, listPlugin]}
          initialView={activeView}
          initialDate={`${month}-01`}
          timeZone={DEFAULT_DISPLAY_TIME_ZONE}
          locale={locale === 'en' ? enGbLocale : viLocale}
          firstDay={1}
          editable={false}
          selectable={false}
          headerToolbar={false}
          dayMaxEvents={3}
          eventOrder="start,-duration,title"
          eventTimeFormat={{ hour: '2-digit', minute: '2-digit', hourCycle: 'h23' }}
          displayEventTime
          displayEventEnd={false}
          moreLinkText={(num) => t('pub.calendar.moreEvents', { count: num })}
          moreLinkHint={(num) => t('pub.calendar.moreHint', { count: num })}
          moreLinkContent={renderMoreLinkContent}
          closeHint={t('pub.calendar.closeHint')}
          eventsHint={t('pub.calendar.eventsHint')}
          noEventsContent={renderNoEventsContent}
          events={calendarEvents}
          eventContent={renderEventContent}
          datesSet={handleDatesSet}
          eventClick={handleEventClick}
        />
      </div>
    </section>
  );
}
