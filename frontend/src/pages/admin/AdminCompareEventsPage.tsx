import { useCallback, useState } from 'react';
import { ArrowLeft, ArrowLeftRight, RefreshCw } from 'lucide-react';
import { Link } from 'react-router-dom';
import { AdminPage, AdminPageHeader } from '../../components/admin/AdminPage';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { LoadingState } from '../../components/ui/Feedback';
import { NativeSelect } from '../../components/ui/NativeSelect';
import { PaginatedList } from '../../components/ui/PaginatedList';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '../../components/ui/shadcn/tabs';
import { apiFetch } from '../../lib/api';
import { formatEventDateTime } from '../../lib/format';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { EventOverlapResponse } from '../../types/generated/EventOverlapResponse';
import { EventPicker, type EventOption } from './compare-events/EventPicker';
import { useComparisonQuery } from './compare-events/useComparisonQuery';

const segments = { both: 'Both events', a_only: 'Only A', b_only: 'Only B' };
type Segment = keyof typeof segments;
type Basis = 'checked_in' | 'registered';
type Slot = 'a' | 'b';

function EventSummary({ slot, event, count, onChoose }: {
  slot: Slot;
  event?: EventOption;
  count?: number;
  onChoose: () => void;
}) {
  const label = slot.toUpperCase();
  return (
    <Card className="ui-flex-col min-w-0 ui-gap-3 p-6 sm:p-7">
      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
        <h2 className="ui-m-0 text-lg ui-font-semibold">Event {label}</h2>
        {count !== undefined && <span className="font-mono text-lg">{count} {count === 1 ? 'attendee' : 'attendees'}</span>}
      </div>
      {event && (
        <div className="flex-1">
          <div className="wrap-anywhere ui-font-medium">{event.title}</div>
          <div className="font-mono ui-text-sm text-text-muted">{formatEventDateTime(event.starts_at)}</div>
        </div>
      )}
      <Button className="self-start min-h-control-lg" variant="outline" onClick={onChoose}>
        {event ? 'Change' : 'Choose'} event {label}
      </Button>
    </Card>
  );
}

function ComparisonList({ report, onPage }: {
  report: EventOverlapResponse;
  onPage: (page: number) => void;
}) {
  const { data, meta } = report;
  if (!data.length) {
    return (
      <Alert action={meta.page > 1 ? <Button variant="outline" onClick={() => onPage(1)}>First page</Button> : null}>
        {meta.page > 1 ? 'This page is empty. Results may have changed.' : 'No attendees in this group.'}
      </Alert>
    );
  }
  return (
    <ul aria-label="Attendees" className="ui-m-0 list-none p-0">
      {data.map((user) => (
        <li key={user.id} className="grid grid-cols-1 ui-gap-1 border-0 border-b border-solid border-border-hairline px-3 py-2 wrap-anywhere hover:bg-surface-muted sm:grid-cols-2 sm:items-center">
          <Link className="ui-flex min-h-control-lg ui-items-center ui-font-medium underline rounded-sm focus-visible:shadow-focus"
            to={`/admin/users/${encodeURIComponent(user.id)}`}>
            {user.name}
          </Link>
          <span className="ui-text-sm text-text-muted">{user.masked_email}</span>
        </li>
      ))}
    </ul>
  );
}

export function AdminCompareEventsPage() {
  useDocumentTitle('Compare events');
  const [events, setEvents] = useState<Partial<Record<Slot, EventOption>>>({});
  const [picker, setPicker] = useState<Slot>();
  const [basis, setBasis] = useState<Basis>('checked_in');
  const [segment, setSegment] = useState<Segment>('both');
  const [page, setPage] = useState(1);
  const a = events.a?.id;
  const b = events.b?.id;
  const load = useCallback(async (signal: AbortSignal) => {
    if (!a || !b || a === b) return;
    const report = await apiFetch<EventOverlapResponse>('/api/v1/admin/analytics/event-overlap', {
      query: { event_a: a, event_b: b, basis, segment, page, page_size: 20 },
      signal,
    });
    return { report, updated: Date.now() };
  }, [a, b, basis, segment, page]);
  const { data, error, loading, refresh } = useComparisonQuery(load);
  const report = data?.report;
  const ready = Boolean(a && b && a !== b);

  return (
    <AdminPage>
      <AdminPageHeader
        title="Compare events"
        description="Choose two events to see which attendees they share."
        actions={<Button asChild variant="outline"><Link to="/admin/analytics">
          <ArrowLeft className="size-ext-16" aria-hidden="true" /> Analytics
        </Link></Button>}
      />
      <div className="grid grid-cols-1 ui-gap-4 md:grid-cols-2">
        {(['a', 'b'] as const).map((slot) => (
          <EventSummary key={slot} slot={slot} event={report?.events[slot] ?? events[slot]}
            count={report?.summary[`${slot}_total`]} onChoose={() => setPicker(slot)} />
        ))}
      </div>
      {picker && (
        <EventPicker title={`Choose event ${picker.toUpperCase()}`}
          excludedId={picker === 'a' ? b : a}
          onClose={() => setPicker(undefined)}
          onSelect={(event) => {
            setEvents({ ...events, [picker]: event });
            setPage(1);
            setPicker(undefined);
          }} />
      )}
      <div className="ui-flex-col ui-gap-2">
        <div className="ui-flex ui-flex-wrap ui-items-end ui-gap-3">
          <label className="ui-flex-col ui-gap-1 ui-font-medium ui-text-sm">
            Compare by
            <NativeSelect className="min-h-control-lg" value={basis} aria-describedby="comparison-help" onChange={(event) => {
              setBasis(event.target.value as Basis);
              setPage(1);
            }}>
              <option value="checked_in">Checked in</option>
              <option value="registered">Registered</option>
            </NativeSelect>
          </label>
          <Button variant="outline" className="min-h-control-lg" disabled={!ready} onClick={() => {
            setEvents({ a: events.b, b: events.a });
            setPage(1);
          }}>
            <ArrowLeftRight className="size-ext-16" aria-hidden="true" /> Swap events
          </Button>
          <Button variant="secondary" className="min-h-control-lg" disabled={!ready || loading} onClick={refresh}>
            <RefreshCw className="size-ext-16" aria-hidden="true" /> Refresh
          </Button>
        </div>
        <div id="comparison-help" className="text-text-muted ui-text-sm">
          {basis === 'checked_in'
            ? 'Counts registered attendees with a recorded check-in. An RSVP alone does not count.'
            : 'Counts registered attendees, including those who did not check in.'}
          {' '}Each person counts once per event. Speaker and volunteer roles are excluded.
        </div>
      </div>
      {report && data && (['a', 'b'] as const).map((slot) => {
        const event = report.events[slot];
        const live = Date.parse(event.starts_at) <= data.updated && data.updated < Date.parse(event.ends_at);
        const pending = event.status === 'published';
        const missing = basis === 'checked_in' && !event.has_check_ins;
        if (!pending && !missing) return null;
        return (
          <Alert key={slot} tone="warning" title={`Event ${slot.toUpperCase()} · ${event.title}`}>
            {pending && (live ? 'This event is in progress. ' : 'This event has not been finalized. ')}
            {missing && 'No attendee check-ins recorded. Attendance may be incomplete. '}
            {pending && 'Results may change. Refresh to see the latest counts.'}
          </Alert>
        );
      })}
      {ready && (
        <Card className="min-w-0 p-6 sm:p-7">
          <Tabs value={segment} onValueChange={(value) => {
            setSegment(value as Segment);
            setPage(1);
          }}>
            <TabsList aria-label="Attendee groups" className="grid w-full grid-cols-3">
              {(Object.keys(segments) as Segment[]).map((key) => (
                <TabsTrigger key={key} value={key} className="min-w-0 flex-col gap-1 px-1 sm:flex-row sm:flex-wrap"
                  aria-label={`${segments[key]} ${report?.summary[key] ?? '…'}`}>
                  <span>{key === 'both' ? <>Both<span className="hidden sm:inline"> events</span></> : segments[key]}</span>
                  <span className="max-w-full wrap-anywhere font-mono">{report?.summary[key] ?? '…'}</span>
                </TabsTrigger>
              ))}
            </TabsList>
            <TabsContent value={segment}>
              <PaginatedList
                buttonSize="lg"
                meta={report?.data.length ? report.meta : undefined}
                onPageChange={setPage}
              >
                {loading && <LoadingState label="Comparing events…" />}
                {error && (
                  <Alert tone="destructive" title="Could not compare events"
                    action={<Button variant="outline" onClick={refresh}>Retry</Button>}>
                    {error}
                  </Alert>
                )}
                {report && <ComparisonList report={report} onPage={setPage} />}
              </PaginatedList>
            </TabsContent>
          </Tabs>
        </Card>
      )}
    </AdminPage>
  );
}
