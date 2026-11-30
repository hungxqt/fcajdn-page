import { useEffect, useLayoutEffect, useRef, type RefObject } from 'react';
import { AlertCircle, Search } from 'lucide-react';
import { Badge } from '../../../components/ui/Card';
import { Button } from '../../../components/ui/Button';
import { EmptyState, LoadingState } from '../../../components/ui/Feedback';
import { Input } from '../../../components/ui/Input';
import { NativeSelect } from '../../../components/ui/NativeSelect';
import { Pagination } from '../../../components/ui/Pagination';
import { eventStatusBadgeTone, eventStatusLabel, formatDateRange } from '../../../lib/format';
import type { EventStatus } from '../../../types/api';
import type { AdminCheckInModel } from './useAdminCheckIn';

export function EventChooser({ model, changeEventButtonRef }: {
  model: AdminCheckInModel;
  changeEventButtonRef: RefObject<HTMLButtonElement | null>;
}) {
  const { selectedEvent, selectedEventError, selectedEventId, chooserOpen, setChooserOpen, searchInput, setSearchInput,
    statusFilter, setStatusFilter, eventsResult, eventsLoading, eventsError, setEventsPage,
    handleSelectEvent } = model;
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

  if (!showChooser) return null;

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
          <Pagination meta={eventsResult.meta} buttonSize="lg" onPageChange={(page) => {
            bottomPageRef.current = null;
            setEventsPage(page);
          }} />
          <div key={eventsResult.meta.page} role="region" aria-label="Event choices" tabIndex={0} className="flex max-h-96 flex-col gap-2 overflow-y-auto focus-visible:shadow-focus">
            {eventsResult.data.map((event) => {
              const selected = event.id === selectedEventId;
              return (
                <button
                  key={event.id}
                  type="button"
                  aria-label={`Select ${event.title}`}
                  aria-pressed={selected}
                  data-slot="event-option"
                  className="grid min-h-control-lg w-full shrink-0 appearance-none grid-cols-[minmax(0,1fr)_auto] items-center gap-x-2 gap-y-1 rounded-md border border-solid border-border-hairline bg-surface-base p-2 text-left sm:gap-3 font-sans text-text-default outline-hidden transition-colors duration-150 hover:bg-surface-muted focus-visible:shadow-focus active:bg-surface-hover data-[selected=true]:border-border-focus data-[selected=true]:bg-surface-muted motion-reduce:transition-none"
                  data-selected={selected}
                  onClick={() => handleSelectEvent(event.id)}
                >
                  <span className="col-span-2 line-clamp-2 font-semibold text-text-strong sm:col-span-1 sm:block sm:truncate" title={event.title}>{event.title}</span>
                  <span className="min-w-0 font-mono text-xs tabular-nums text-text-muted sm:row-start-2">{formatDateRange(event.starts_at, event.ends_at)}</span>
                  <Badge className="justify-self-end sm:col-start-2 sm:row-span-2 sm:row-start-1" tone={eventStatusBadgeTone(event.status)}>{eventStatusLabel(event.status)}</Badge>
                </button>
              );
            })}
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
