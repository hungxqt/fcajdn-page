import { useCallback, useEffect, useState } from 'react';
import { Link } from 'react-router-dom';
import { Calendar, ClipboardCheck, MapPin, QrCode, Search, ShieldCheck, Users } from 'lucide-react';
import { AccountFrame } from '../../components/me/AccountFrame';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { Input } from '../../components/ui/Input';
import { NativeSelect } from '../../components/ui/NativeSelect';
import { Pagination } from '../../components/ui/Pagination';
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

  useEffect(() => {
    const timer = window.setTimeout(() => {
      const clean = searchInput.trim();
      setDebouncedQuery(clean.length >= 2 ? clean : '');
      setPage(1);
    }, 250);
    return () => window.clearTimeout(timer);
  }, [searchInput]);

  const load = useCallback(async (signal?: AbortSignal) => {
    setLoading(true);
    setError(null);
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
      }
    } catch (err) {
      if (err instanceof DOMException && err.name === 'AbortError') return;
      if (!signal?.aborted) {
        setError(getFriendlyErrorMessage(err));
      }
    } finally {
      if (!signal?.aborted) {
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

        <div className="grid grid-cols-1 gap-3 md:grid-cols-3">
          <label className="relative block">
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
          <div className="ui-flex ui-flex-col ui-gap-4">
            {result.data.map((ev) => (
              <Card key={ev.id} className="ui-flex ui-flex-col ui-gap-4">
                <div className="ui-flex ui-flex-wrap ui-items-start ui-justify-between ui-gap-3">
                  <div className="min-w-0">
                    <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                      <Badge tone={eventStatusBadgeTone(ev.status)}>
                        {eventStatusLabel(ev.status)}
                      </Badge>
                      <Badge tone="ink">
                        <ShieldCheck className="size-3.5" aria-hidden="true" />
                        {staffRoleLabel(ev.staff_role)}
                      </Badge>
                      {ev.staff_role === 'co_organizer' &&
                      typeof ev.pending_application_count === 'number' ? (
                        <Badge tone="neutral" className="tabular-nums">
                          {ev.pending_application_count} pending reviews
                        </Badge>
                      ) : null}
                    </div>
                    <h2 className="ui-m-0 ui-mt-2 text-lg font-semibold text-text-strong">
                      <Link
                        to={`/events/${encodeURIComponent(ev.id)}`}
                        className="text-text-strong no-underline hover:underline"
                      >
                        {ev.title}
                      </Link>
                    </h2>
                    <div className="ui-mt-2 ui-flex ui-flex-col ui-gap-1 text-sm text-text-muted">
                      <span className="ui-flex ui-items-center ui-gap-2 font-mono tabular-nums">
                        <Calendar className="size-4 shrink-0" aria-hidden="true" />
                        {formatDateRange(ev.starts_at, ev.ends_at)}
                      </span>
                      <span className="ui-flex ui-items-center ui-gap-2">
                        <MapPin className="size-4 shrink-0" aria-hidden="true" />
                        {formatEventLocation({
                          type: ev.location.type,
                          venue_name: ev.location.venue_name,
                          venue_address: ev.location.venue_address,
                          online_url: null,
                        })}
                      </span>
                    </div>
                  </div>
                </div>

                <div className="ui-flex ui-flex-wrap ui-gap-2 border-x-0 border-b-0 border-t border-solid border-border-hairline pt-3">
                  <Button asChild size="sm">
                    <Link to={`/admin/check-in?event_id=${encodeURIComponent(ev.id)}`}>
                      <QrCode className="size-4" aria-hidden="true" />
                      Open check-in
                    </Link>
                  </Button>
                  {ev.staff_role === 'co_organizer' ? (
                    <>
                      <Button asChild size="sm" variant="outline">
                        <Link to={`/admin/registrations?event_id=${encodeURIComponent(ev.id)}`}>
                          <Users className="size-4" aria-hidden="true" />
                          Attendee queue
                        </Link>
                      </Button>
                      <Button asChild size="sm" variant="outline">
                        <Link to={`/admin/review?event_id=${encodeURIComponent(ev.id)}`}>
                          <ClipboardCheck className="size-4" aria-hidden="true" />
                          Speaker proposals
                        </Link>
                      </Button>
                    </>
                  ) : null}
                  <Button asChild size="sm" variant="secondary">
                    <Link to={`/events/${encodeURIComponent(ev.id)}`}>View public page</Link>
                  </Button>
                </div>
              </Card>
            ))}

            <Pagination meta={result.meta} onPageChange={setPage} />
          </div>
        )}
      </div>
    </AccountFrame>
  );
}
