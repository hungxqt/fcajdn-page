import { useEffect, useId, useLayoutEffect, useRef, useState, type RefObject } from 'react';
import { AlertCircle, Search } from 'lucide-react';
import { Badge } from '../../../components/ui/Card';
import { Button } from '../../../components/ui/Button';
import { EmptyState, LoadingState } from '../../../components/ui/Feedback';
import { Input } from '../../../components/ui/Input';
import { NativeSelect } from '../../../components/ui/NativeSelect';
import { Pagination } from '../../../components/ui/Pagination';
import { eventStatusBadgeTone, eventStatusLabel, formatDateRange, formatEventDateTime } from '../../../lib/format';
import { computeCheckInWindowBounds } from '../../../lib/tickets';
import type { EventStatus } from '../../../types/api';
import type { AdminCheckInModel, CheckInEventOption } from './useAdminCheckIn';

function gateWindow(event: CheckInEventOption) {
  if (event.status !== 'published') return null;
  const { opensAtIso, closesAtIso } = computeCheckInWindowBounds(event.starts_at, event.ends_at);
  if (!opensAtIso || !closesAtIso) return null;
  const opensAt = Date.parse(opensAtIso);
  const closesAt = Date.parse(closesAtIso);
  return opensAt < closesAt ? { opensAtIso, opensAt, closesAt } : null;
}

export function EventChooser({ model, changeEventButtonRef }: {
  model: AdminCheckInModel;
  changeEventButtonRef: RefObject<HTMLButtonElement | null>;
}) {
  const { selectedEvent, selectedEventError, selectedEventId, chooserOpen, setChooserOpen, searchInput, setSearchInput,
    statusFilter, setStatusFilter, eventsResult, eventsLoading, eventsError, setEventsPage,
    handleSelectEvent } = model;
  const optionId = useId();
  const [clock, setClock] = useState(() => Date.now());
  const chooserSearchRef = useRef<HTMLInputElement | null>(null);
  const chooserHeadingRef = useRef<HTMLHeadingElement>(null);
  const bottomPageRef = useRef<number | null>(null);
  const previousChooserOpenRef = useRef(chooserOpen);
  const returnFocusPendingRef = useRef(false);

  useEffect(() => {
    const wasOpen = previousChooserOpenRef.current;
    previousChooserOpenRef.current = chooserOpen;
    if (!chooserOpen && wasOpen) {
      returnFocusPendingRef.current = true;
    }
    const timer = window.setTimeout(() => {
      if (chooserOpen && !wasOpen && selectedEvent) {
        returnFocusPendingRef.current = false;
        chooserSearchRef.current?.focus();
      }
      if (!chooserOpen && selectedEvent && returnFocusPendingRef.current) {
        returnFocusPendingRef.current = false;
        changeEventButtonRef.current?.focus();
      }
    }, 0);
    return () => window.clearTimeout(timer);
  }, [changeEventButtonRef, chooserOpen, selectedEvent]);

  const showChooser = chooserOpen || Boolean(selectedEventError);
  useLayoutEffect(() => {
    if (!showChooser || eventsError) {
      bottomPageRef.current = null;
      return;
    }
    if (bottomPageRef.current !== null && bottomPageRef.current === eventsResult?.meta.page) {
      bottomPageRef.current = null;
      chooserHeadingRef.current?.focus({ preventScroll: true });
      chooserHeadingRef.current?.scrollIntoView?.({ block: 'start' });
    }
  }, [showChooser, eventsError, eventsResult?.meta.page]);

  useEffect(() => {
    if (!showChooser || !eventsResult) return;
    let timer: number | undefined;
    const refresh = () => {
      const now = Date.now();
      setClock(now);
      const nextBoundary = Math.min(...eventsResult.data.flatMap((event) => {
        const window = gateWindow(event);
        return window ? [window.opensAt, window.closesAt].filter((instant) => instant > now) : [];
      }));
      if (Number.isFinite(nextBoundary)) {
        timer = setTimeout(refresh, Math.min(nextBoundary - now, 2_147_483_647));
      }
    };
    timer = setTimeout(refresh, 0);
    return () => clearTimeout(timer);
  }, [eventsResult, showChooser]);

  if (!showChooser) return null;

  const options = (eventsResult?.data ?? []).map((event) => {
    const window = gateWindow(event);
    const open = window !== null && window.opensAt <= clock && clock < window.closesAt;
    const upcoming = window !== null && clock < window.opensAt;
    return { event, window, open, upcoming };
  });
  const priority = options.filter(({ open, upcoming }) => open || upcoming).sort((a, b) =>
    Number(b.open) - Number(a.open) || (a.window?.opensAt ?? 0) - (b.window?.opensAt ?? 0),
  );
  const otherEvents = options.filter(({ open, upcoming }) => !open && !upcoming);
  const optionGroups = [
    { label: 'Open and upcoming check-in', options: priority },
    { label: 'Other events and history', options: otherEvents },
  ];

  return (
    <section id="checkin-event-chooser" className="ui-flex ui-flex-col ui-gap-4 rounded-md border border-solid border-border-hairline bg-surface-base p-3 shadow-card sm:p-6 [&>nav]:mt-0" aria-labelledby="checkin-event-chooser-heading">
      <div className="ui-flex ui-items-start ui-justify-between ui-gap-4">
        <h2 ref={chooserHeadingRef} id="checkin-event-chooser-heading" tabIndex={-1} className="ui-m-0 scroll-mt-24 rounded-sm text-lg ui-font-semibold text-text-strong focus-visible:shadow-focus">Choose event</h2>
        {selectedEvent ? <Button variant="secondary" onClick={() => setChooserOpen(false)}>Collapse</Button> : null}
      </div>

      <div className="grid gap-x-4 gap-y-3 md:grid-cols-2">
        <label className="relative block">
          <span className="sr-only">Search check-in events</span>
          <Search className="pointer-events-none absolute left-4 top-1/2 size-ext-16 -translate-y-1/2 text-text-subtle" aria-hidden="true" />
          <Input ref={chooserSearchRef} type="search" className="min-h-control-lg pl-8" placeholder="Search by event name..." value={searchInput} onChange={(event) => {
            bottomPageRef.current = null;
            setSearchInput(event.target.value);
          }} />
        </label>
        <NativeSelect
          aria-label="Filter by event status"
          className="min-h-control-lg w-full md:w-auto"
          value={statusFilter}
          onChange={(event) => {
            bottomPageRef.current = null;
            setStatusFilter(event.target.value as EventStatus | 'all');
            setEventsPage(1);
          }}
        >
          <option value="all">All statuses</option>
          <option value="published">Published</option>
          <option value="completed">Completed</option>
          <option value="cancelled">Canceled</option>
          {model.isGlobalAdmin ? <option value="draft">Draft</option> : null}
        </NativeSelect>
      </div>

      {eventsError ? (
        <div className="ui-flex ui-gap-3 rounded-md border border-solid border-status-error-ring bg-status-error-surface p-4 ui-text-sm text-status-error-text" role="alert">
          <AlertCircle className="size-6 shrink-0" aria-hidden="true" /><span>{eventsError}</span>
        </div>
      ) : null}

      {eventsLoading && !eventsResult ? <LoadingState label="Loading events..." /> : !eventsResult || eventsResult.data.length === 0 ? (
        <EmptyState title="No matching events" description="Try a different keyword or adjust the event status filter." />
      ) : (
        <>
          {eventsResult.meta.total_pages > 1 ? (
            <p className="m-0 text-sm text-text-muted">
              Within each page, open check-in appears first, followed by upcoming check-in.
            </p>
          ) : null}
          <Pagination meta={eventsResult.meta} buttonSize="lg" onPageChange={(page) => {
            bottomPageRef.current = null;
            setEventsPage(page);
          }} />
          <div key={eventsResult.meta.page} role="region" aria-label="Event choices" tabIndex={0} className="flex max-h-96 flex-col gap-2 overflow-y-auto focus-visible:shadow-focus">
            {priority.length === 0 && statusFilter === 'all' && !searchInput.trim() ? (
              <p className="m-0 text-sm text-text-muted">No open or upcoming check-in on this page.</p>
            ) : null}
            {optionGroups.filter((group) => group.options.length > 0).map((group) => (
              <section key={group.label} className="flex flex-col gap-2" aria-label={group.label}>
                <h3 className="m-0 text-sm font-semibold text-text-strong">{group.label}</h3>
                {group.options.map(({ event, window, open, upcoming }) => {
                  const selected = event.id === selectedEventId;
                  const status = open ? 'Check-in open' : upcoming ? 'Check-in upcoming'
                    : window ? 'Check-in closed' : eventStatusLabel(event.status);
                  const dateId = `${optionId}-${event.id}-time`;
                  const statusId = `${optionId}-${event.id}-status`;
                  return (
                    <button
                      key={event.id}
                      type="button"
                      aria-label={`Select ${event.title}`}
                      aria-describedby={`${statusId} ${dateId}`}
                      aria-pressed={selected}
                      data-slot="event-option"
                      className="flex min-h-control-lg w-full shrink-0 appearance-none flex-wrap items-center justify-between gap-x-3 gap-y-1 rounded-md border border-solid border-border-hairline bg-surface-base p-2 text-left font-sans text-text-default outline-hidden transition-colors duration-150 hover:bg-surface-muted focus-visible:shadow-focus active:bg-surface-hover data-[selected=true]:border-border-focus data-[selected=true]:bg-surface-muted motion-reduce:transition-none"
                      data-selected={selected}
                      onClick={() => handleSelectEvent(event.id)}
                    >
                      <span className="flex min-w-0 flex-1 flex-col gap-1">
                        <span className="line-clamp-2 break-words font-semibold text-text-strong" title={event.title}>{event.title}</span>
                        <span id={dateId} className="font-mono text-xs tabular-nums text-text-muted">
                          {window && (open || upcoming)
                            ? `${open ? 'Opened' : 'Opens'} ${formatEventDateTime(window.opensAtIso)}`
                            : formatDateRange(event.starts_at, event.ends_at)}
                        </span>
                      </span>
                      <Badge id={statusId} className="shrink-0 whitespace-nowrap" tone={open ? 'ink' : upcoming ? 'outline' : eventStatusBadgeTone(event.status)}>{status}</Badge>
                    </button>
                  );
                })}
              </section>
            ))}
          </div>
          <Pagination meta={eventsResult.meta} buttonSize="lg" onPageChange={(page) => {
            bottomPageRef.current = page;
            setEventsPage(page);
          }} />
        </>
      )}
    </section>
  );
}
