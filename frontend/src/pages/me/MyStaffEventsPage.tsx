import { useCallback, useEffect, useRef, useState } from 'react';
import { Link } from 'react-router-dom';
import { BarChart3, Calendar, ClipboardCheck, MapPin, QrCode, Search, ShieldCheck, Sparkles, Users } from 'lucide-react';
import { useEventStream } from '../../hooks/useEventStream';
import { AccountFrame } from '../../components/me/AccountFrame';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge } from '../../components/ui/Card';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { Input } from '../../components/ui/Input';
import { NativeSelect } from '../../components/ui/NativeSelect';
import { PaginatedList } from '../../components/ui/PaginatedList';
import { listMyStaffEvents } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { eventStatusBadgeTone, eventStatusLabel, formatDateRange } from '../../lib/format';
import { formatEventLocation } from '../../lib/eventFormat';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { EventStaffRole, ListResponse, StaffEventSummaryView } from '../../types/api';

function staffRoleLabel(role: EventStaffRole): string {
  return role === 'co_organizer' ? 'Co-organizer' : 'Check-in staff';
}

export function MyStaffEventsPage() {
  useDocumentTitle('Staff events');

  const [statusFilter, setStatusFilter] = useState<'all' | 'upcoming' | 'past'>('all');
  const [roleFilter, setRoleFilter] = useState<'all' | EventStaffRole>('all');
  const [searchInput, setSearchInput] = useState('');
  const [debouncedQuery, setDebouncedQuery] = useState('');
  const [page, setPage] = useState(1);

  const [result, setResult] = useState<ListResponse<StaffEventSummaryView> | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const resultRef = useRef(result);
  useEffect(() => {
    resultRef.current = result;
  }, [result]);

  useEffect(() => {
    const timer = window.setTimeout(() => {
      const clean = searchInput.trim();
      setDebouncedQuery(clean.length >= 2 ? clean : '');
      setPage(1);
    }, 250);
    return () => window.clearTimeout(timer);
  }, [searchInput]);

  const load = useCallback(async (signal?: AbortSignal, silent = false) => {
    const skipSpinner = silent && resultRef.current !== null;
    if (!skipSpinner) {
      setLoading(true);
      setError(null);
    }
    try {
      const res = await listMyStaffEvents({
        status: statusFilter === 'all' ? undefined : statusFilter,
        staff_role: roleFilter === 'all' ? undefined : roleFilter,
        q: debouncedQuery || undefined,
        page,
        page_size: 20,
        signal,
      });
      if (!signal?.aborted) {
        setResult(res);
        setError(null);
      }
    } catch (err) {
      if (err instanceof DOMException && err.name === 'AbortError') return;
      if (!signal?.aborted && !skipSpinner) {
        setError(getFriendlyErrorMessage(err));
      }
    } finally {
      if (!signal?.aborted && !skipSpinner) {
        setLoading(false);
      }
    }
  }, [debouncedQuery, page, roleFilter, statusFilter]);

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void load(controller.signal);
      }
    });
    return () => controller.abort();
  }, [load]);

  useEventStream({
    module: 'realtime.admin_dashboard',
    topics: ['me:staff'],
    onEvent: () => void load(undefined, true),
    onResync: () => void load(undefined, true),
  });

  return (
    <AccountFrame>
      <div className="ui-flex ui-flex-col ui-gap-6">
        <header className="ui-flex ui-flex-wrap ui-items-end ui-justify-between ui-gap-4">
          <div>
            <h1 className="ui-m-0 text-2xl font-semibold tracking-heading text-text-strong sm:text-5xl">
              Staff assignments
            </h1>
            <p className="ui-m-0 ui-mt-2 text-sm text-text-muted">
              Events where you hold scoped gate check-in or co-organizer responsibilities.
            </p>
          </div>
          <Button asChild variant="outline" size="sm">
            <Link to="/me">My events</Link>
          </Button>
        </header>

        <div className="grid grid-cols-2 gap-3 md:grid-cols-3">
          <label className="relative col-span-2 block md:col-span-1">
            <span className="sr-only">Search staff events</span>
            <Search
              className="pointer-events-none absolute left-3 top-1/2 size-4 -translate-y-1/2 text-text-subtle"
              aria-hidden="true"
            />
            <Input
              type="search"
              placeholder="Search by event name..."
              className="pl-9"
              value={searchInput}
              onChange={(e) => setSearchInput(e.target.value)}
            />
          </label>
          <NativeSelect
            aria-label="Filter by timeframe"
            value={statusFilter}
            onChange={(e) => {
              setStatusFilter(e.target.value as 'all' | 'upcoming' | 'past');
              setPage(1);
            }}
          >
            <option value="all">All events</option>
            <option value="upcoming">Upcoming</option>
            <option value="past">Past</option>
          </NativeSelect>
          <NativeSelect
            aria-label="Filter by staff role"
            value={roleFilter}
            onChange={(e) => {
              setRoleFilter(e.target.value as 'all' | EventStaffRole);
              setPage(1);
            }}
          >
            <option value="all">All roles</option>
            <option value="check_in_staff">Check-in staff</option>
            <option value="co_organizer">Co-organizer</option>
          </NativeSelect>
        </div>

        {loading && !result ? (
          <LoadingState label="Loading your staff assignments..." />
        ) : error ? (
          <Alert
            tone="destructive"
            title="Could not load staff events"
            action={
              <Button size="sm" variant="secondary" onClick={() => void load()}>
                Try again
              </Button>
            }
          >
            {error}
          </Alert>
        ) : !result || result.data.length === 0 ? (
          <EmptyState
            title="No staff assignments found"
            description="Events where an organizer grants you check-in or co-organizer access appear here."
          />
        ) : (
          <PaginatedList meta={result.meta} onPageChange={setPage}>
            <ul role="list" aria-label="Staff assignments" className="ui-m-0 list-none rounded-md border border-solid border-border-hairline bg-surface-base p-0">
              {result.data.map((ev) => (
                <li key={ev.id} className="border-x-0 border-t-0 border-b border-solid border-border-hairline px-4 py-3 last:border-b-0">
                  <div className="ui-flex ui-flex-wrap ui-items-baseline ui-justify-between ui-gap-2">
                    <h2 className="ui-m-0 min-w-0 wrap-anywhere text-base font-semibold text-text-strong">
                      <Link to={`/events/${encodeURIComponent(ev.id)}`} className="underline underline-offset-4">
                        {ev.title}
                      </Link>
                    </h2>
                    <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-1">
                      <Badge tone={eventStatusBadgeTone(ev.status)}>{eventStatusLabel(ev.status)}</Badge>
                      <Badge tone="ink">
                        <ShieldCheck className="size-3.5" aria-hidden="true" />
                        {staffRoleLabel(ev.staff_role)}
                      </Badge>
                    </div>
                  </div>
                  <div className="ui-flex ui-flex-wrap gap-x-4 gap-y-1 pt-1 text-xs text-text-muted">
                    <span className="ui-flex ui-items-center ui-gap-1 tabular-nums">
                      <Calendar className="size-3.5 shrink-0" aria-hidden="true" />
                      {formatDateRange(ev.starts_at, ev.ends_at)}
                    </span>
                    <span className="ui-flex min-w-0 ui-items-center ui-gap-1 wrap-anywhere">
                      <MapPin className="size-3.5 shrink-0" aria-hidden="true" />
                      {formatEventLocation({
                        type: ev.location.type,
                        venue_name: ev.location.venue_name,
                        venue_address: ev.location.venue_address,
                        online_url: null,
                      })}
                    </span>
                  </div>
                  <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2 pt-2">
                    <Button asChild size="sm">
                      <Link to={`/admin/check-in?event_id=${encodeURIComponent(ev.id)}`}>
                        <QrCode className="size-4" aria-hidden="true" />
                        Open check-in
                      </Link>
                    </Button>
                    {ev.staff_role === 'co_organizer' ? (
                      <details>
                        <summary className="min-h-7 cursor-pointer text-sm font-medium outline-none focus-visible:shadow-focus">
                          Review queues{typeof ev.pending_application_count === 'number'
                            ? ` (${ev.pending_application_count} pending)`
                            : ''}
                        </summary>
                        <div className="ui-flex ui-flex-wrap ui-gap-2 pt-1">
                          <Button asChild size="sm" variant="outline">
                            <Link to={`/admin/registrations?event_id=${encodeURIComponent(ev.id)}`}>
                              <Users className="size-4" aria-hidden="true" /> Attendee queue
                            </Link>
                          </Button>
                          <Button asChild size="sm" variant="outline">
                            <Link to={`/admin/review?event_id=${encodeURIComponent(ev.id)}`}>
                              <ClipboardCheck className="size-4" aria-hidden="true" /> Speaker proposals
                            </Link>
                          </Button>
                          <Button asChild size="sm" variant="outline">
                            <Link to={`/admin/events/${encodeURIComponent(ev.id)}/lucky-draw/present`}>
                              <Sparkles className="size-4" aria-hidden="true" /> Lucky Draw Stage
                            </Link>
                          </Button>
                          <Button asChild size="sm" variant="outline">
                            <Link to={`/admin/events/${encodeURIComponent(ev.id)}/live-polls/present`}>
                              <BarChart3 className="size-4" aria-hidden="true" /> Live Polls Stage
                            </Link>
                          </Button>
                        </div>
                      </details>
                    ) : null}
                  </div>
                </li>
              ))}
            </ul>
          </PaginatedList>
        )}
      </div>
    </AccountFrame>
  );
}
