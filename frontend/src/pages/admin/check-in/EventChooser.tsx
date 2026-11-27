import { useEffect, useRef } from 'react';
import { AlertCircle, CalendarDays, Search } from 'lucide-react';
import { Badge } from '../../../components/ui/Card';
import { Button } from '../../../components/ui/Button';
import { EmptyState, LoadingState } from '../../../components/ui/Feedback';
import { Input } from '../../../components/ui/Input';
import { NativeSelect } from '../../../components/ui/NativeSelect';
import { Pagination } from '../../../components/ui/Pagination';
import { eventStatusBadgeTone, eventStatusLabel, formatDateRange } from '../../../lib/format';
import type { EventStatus } from '../../../types/api';
import type { AdminCheckInModel } from './useAdminCheckIn';

export function EventChooser({ model }: { model: AdminCheckInModel }) {
  const { selectedEvent, selectedEventId, chooserOpen, setChooserOpen, searchInput, setSearchInput,
    statusFilter, setStatusFilter, eventsResult, eventsLoading, eventsError, setEventsPage,
    handleSelectEvent } = model;
  const chooserSearchRef = useRef<HTMLInputElement | null>(null);
  const selectedSummaryRef = useRef<HTMLElement | null>(null);
  const previousChooserOpenRef = useRef(chooserOpen);
  const focusSummaryPendingRef = useRef(false);

  useEffect(() => {
    const wasOpen = previousChooserOpenRef.current;
    previousChooserOpenRef.current = chooserOpen;
    if (!chooserOpen && wasOpen) {
      focusSummaryPendingRef.current = true;
    }
    const timer = window.setTimeout(() => {
      if (chooserOpen && !wasOpen && selectedEvent) {
        focusSummaryPendingRef.current = false;
        chooserSearchRef.current?.focus();
      }
      if (!chooserOpen && selectedEvent && focusSummaryPendingRef.current) {
        focusSummaryPendingRef.current = false;
        selectedSummaryRef.current?.focus();
      }
    }, 0);
    return () => window.clearTimeout(timer);
  }, [chooserOpen, selectedEvent]);

  if (selectedEvent && !chooserOpen) {
    return (
      <section ref={selectedSummaryRef} tabIndex={-1} className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2 rounded-md border border-solid border-border-hairline bg-surface-base p-2 shadow-card sm:ui-gap-4 sm:p-6" aria-label="Event being checked in">
        <div className="min-w-0 ui-flex-1">
          <p className="ui-m-0 ui-text-xs uppercase tracking-wider text-text-subtle max-sm:sr-only">Selected event</p>
          <p className="ui-m-0 ui-font-semibold text-text-strong sm:ui-mt-2 sm:text-lg">{selectedEvent.title}</p>
        </div>
        <Button variant="outline" size="lg" onClick={() => setChooserOpen(true)}>Change event</Button>
      </section>
    );
  }

  return (
    <section className="ui-flex ui-flex-col ui-gap-4 rounded-md border border-solid border-border-hairline bg-surface-base p-6 shadow-card" aria-labelledby="checkin-event-chooser-heading">
      <div className="ui-flex ui-items-start ui-justify-between ui-gap-4">
        <div>
          <h2 id="checkin-event-chooser-heading" className="ui-m-0 text-lg ui-font-semibold text-text-strong">Choose event</h2>
          <p className="ui-m-0 ui-mt-2 ui-text-sm text-text-muted">Choose the correct event before opening the camera or entering a ticket code.</p>
        </div>
        {selectedEvent ? <Button variant="secondary" onClick={() => setChooserOpen(false)}>Collapse</Button> : null}
      </div>

      <div className="grid gap-x-4 gap-y-3 md:grid-cols-2">
        <label className="relative block">
          <span className="sr-only">Search check-in events</span>
          <Search className="pointer-events-none absolute left-4 top-1/2 size-ext-16 -translate-y-1/2 text-text-subtle" aria-hidden="true" />
          <Input ref={chooserSearchRef} type="search" className="min-h-control-lg pl-8" placeholder="Search by event name..." value={searchInput} onChange={(event) => setSearchInput(event.target.value)} />
        </label>
        <NativeSelect
          aria-label="Filter by event status"
          className="min-h-control-lg w-full md:w-auto"
          value={statusFilter}
          onChange={(event) => { setStatusFilter(event.target.value as EventStatus | 'all'); setEventsPage(1); }}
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
          <div className="ui-flex ui-flex-col ui-gap-2">
            {eventsResult.data.map((event) => {
              const selected = event.id === selectedEventId;
              return (
                <button
                  key={event.id}
                  type="button"
                  aria-label={`Select ${event.title}`}
                  aria-pressed={selected}
                  data-slot="event-option"
                  className="ui-flex min-h-control-lg w-full appearance-none ui-items-center ui-justify-between ui-gap-4 rounded-md border border-solid border-border-hairline bg-surface-base p-4 text-left font-sans text-text-default outline-hidden transition-colors duration-150 hover:bg-surface-muted focus-visible:shadow-focus active:bg-surface-hover data-[selected=true]:border-border-focus data-[selected=true]:bg-surface-muted motion-reduce:transition-none"
                  data-selected={selected}
                  onClick={() => handleSelectEvent(event.id)}
                >
                  <span className="ui-flex min-w-0 ui-flex-1 ui-items-center ui-gap-3">
                    <CalendarDays className="size-6 shrink-0 text-text-muted" aria-hidden="true" />
                    <span className="min-w-0">
                      <span className="block wrap-anywhere ui-font-semibold text-text-strong" title={event.title}>{event.title}</span>
                      <span className="block font-mono ui-text-xs tabular-nums text-text-muted">{formatDateRange(event.starts_at, event.ends_at)}</span>
                    </span>
                  </span>
                  <Badge tone={eventStatusBadgeTone(event.status)}>{eventStatusLabel(event.status)}</Badge>
                </button>
              );
            })}
          </div>
          <Pagination meta={eventsResult.meta} buttonSize="lg" onPageChange={setEventsPage} />
        </>
      )}
    </section>
  );
}
