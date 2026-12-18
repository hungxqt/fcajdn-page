import { useCallback, useRef, useState } from 'react';
import { ArrowLeft, ArrowLeftRight, RefreshCw } from 'lucide-react';
import { Link, useSearchParams } from 'react-router-dom';
import { AdminPage, AdminPageHeader } from '../../components/admin/AdminPage';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { LoadingState } from '../../components/ui/Feedback';
import { NativeSelect } from '../../components/ui/NativeSelect';
import { PaginatedList } from '../../components/ui/PaginatedList';
import { Tabs, TabsContent, TabsList, TabsTrigger } from '../../components/ui/shadcn/tabs';
import { apiFetch } from '../../lib/api';
import { displayDayInVietnamTime, formatEventDateTime } from '../../lib/format';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { EventOverlapResponse } from '../../types/generated/EventOverlapResponse';
import { EventPicker, type EventOption } from './compare-events/EventPicker';
import { useComparisonQuery } from './compare-events/useComparisonQuery';

const segments = { both: 'Both events', a_only: 'Only A', b_only: 'Only B' };
type Segment = keyof typeof segments;
type Basis = 'checked_in' | 'registered';
type Slot = 'a' | 'b';

const uuidPattern = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

function readEventId(params: URLSearchParams, key: string) {
  const id = params.get(key);
  return id?.length === 36 && uuidPattern.test(id) ? id.toLowerCase() : undefined;
}

function readComparison(params: URLSearchParams): {
  a?: string;
  b?: string;
  basis: Basis;
  segment: Segment;
  page: number;
} {
  const a = readEventId(params, 'event_a');
  const b = readEventId(params, 'event_b');
  const basis = params.get('basis');
  const segment = params.get('segment');
  const rawPage = params.get('page') ?? '';
  const page = /^\d+$/.test(rawPage) ? Number(rawPage) : 1;
  return {
    a,
    b: b === a ? undefined : b,
    basis: basis === 'registered' ? basis : 'checked_in',
    segment: segment === 'a_only' || segment === 'b_only' ? segment : 'both',
    page: page >= 1 && page <= 1_000_000 ? page : 1,
  };
}

function EventSummary({ slot, selected, event, count, basis, onChoose, onClear }: {
  slot: Slot;
  selected: boolean;
  event?: EventOption;
  count?: number;
  basis: Basis;
  onChoose: () => void;
  onClear: () => void;
}) {
  const label = slot.toUpperCase();
  const chooseButton = useRef<HTMLButtonElement>(null);
  return (
    <Card className="ui-flex-col min-w-0 ui-gap-3 p-6 sm:p-7">
      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
        <h2 className="ui-m-0 text-lg ui-font-semibold">Event {label}</h2>
        {count !== undefined && (
          <span className="font-mono text-lg">{count} {basis === 'checked_in' ? 'checked in' : 'registered'}</span>
        )}
      </div>
      {event && (
        <div className="flex-1">
          <div className="wrap-anywhere ui-font-medium">{event.title}</div>
          <div className="font-mono ui-text-sm text-text-muted">{formatEventDateTime(event.starts_at)}</div>
        </div>
      )}
      <div className="ui-flex ui-flex-wrap ui-gap-2">
        <Button ref={chooseButton} className="min-h-control-lg" variant="outline" onClick={onChoose}>
          {selected ? 'Change' : 'Choose'} event {label}
        </Button>
        {selected && (
          <Button className="min-h-control-lg" variant="outline" aria-label={`Clear event ${label}`} onClick={() => {
            onClear();
            chooseButton.current?.focus();
          }}>
            Clear
          </Button>
        )}
      </div>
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
  const [params, setParams] = useSearchParams();
  const basisSelect = useRef<HTMLSelectElement>(null);
  const [knownEvents, setKnownEvents] = useState<Record<string, EventOption>>({});
  const [picker, setPicker] = useState<Slot>();
  const comparison = readComparison(params);
  const { a, b, basis, segment, page } = comparison;

  function updateComparison(changes: Partial<typeof comparison>) {
    const next = { ...comparison, ...changes };
    const query: Record<string, string> = { basis: next.basis, segment: next.segment, page: String(next.page) };
    if (next.a) query.event_a = next.a;
    if (next.b) query.event_b = next.b;
    setParams(query, { replace: true });
  }

  const changeBasis = (basis: Basis) => updateComparison({ basis, page: 1 });
  const changePage = (page: number) => updateComparison({ page });

  const load = useCallback(async (signal: AbortSignal) => {
    if (!a || !b) return;
    const report = await apiFetch<EventOverlapResponse>('/api/v1/admin/attendee-overlap', {
      query: { event_a: a, event_b: b, basis, segment, page, page_size: 20 },
      signal,
    });
    if (!signal.aborted) {
      // Keep event names visible while the next report is loading or after clearing a slot.
      setKnownEvents((known) => ({ ...known, [a]: report.events.a, [b]: report.events.b }));
    }
    return { report, updated: Date.now() };
  }, [a, b, basis, segment, page]);
  const { data, error, loading, refresh } = useComparisonQuery(load);
  const report = data?.report;
  const ready = Boolean(a && b);

  // A partially filled URL has no overlap report from which to read event details.
  const loneId = ready ? undefined : a ?? b;
  const detailId = loneId && !knownEvents[loneId] ? loneId : undefined;
  const loadDetail = useCallback(async (signal: AbortSignal) => {
    if (!detailId) return;
    return apiFetch<EventOption>(`/api/v1/admin/events/${encodeURIComponent(detailId)}`, { signal });
  }, [detailId]);
  const { data: loneEvent } = useComparisonQuery(loadDetail);

  return (
    <AdminPage>
      <AdminPageHeader
        title="Compare events"
        actions={<Button asChild variant="outline"><Link to="/admin/analytics">
          <ArrowLeft className="size-ext-16" aria-hidden="true" /> Analytics
        </Link></Button>}
      />
      <div className="ui-flex-col ui-gap-2">
        <label className="ui-flex-col self-start ui-gap-1 ui-font-medium ui-text-sm">
          Compare by
          <NativeSelect ref={basisSelect} className="min-h-control-lg" value={basis}
            aria-describedby="comparison-help comparison-rules"
            onChange={(event) => changeBasis(event.target.value as Basis)}>
            <option value="checked_in">Checked in</option>
            <option value="registered">Registered</option>
          </NativeSelect>
        </label>
        <p id="comparison-help" className="ui-m-0 text-text-muted ui-text-sm">
          {basis === 'checked_in'
            ? "See who checked in at both events or just one. Registration alone doesn't count."
            : 'See who registered for both events or just one.'}
        </p>
        <p id="comparison-rules" className="ui-m-0 text-text-muted ui-text-sm">
          Each person counts once per event. Speakers and volunteers are not counted.
        </p>
      </div>
      <div className="grid grid-cols-1 ui-gap-4 md:grid-cols-2">
        {(['a', 'b'] as const).map((slot) => {
          const id = comparison[slot];
          const event = id ? report?.events[slot] ?? knownEvents[id] ?? loneEvent : undefined;
          return (
            <EventSummary key={slot} slot={slot} selected={Boolean(id)} event={event} basis={basis}
              count={report?.summary[`${slot}_total`]} onChoose={() => setPicker(slot)}
              onClear={() => updateComparison({ [slot]: undefined, page: 1 })} />
          );
        })}
      </div>
      {picker && (
        <EventPicker title={`Choose event ${picker.toUpperCase()}`}
          excludedId={picker === 'a' ? b : a}
          onClose={() => setPicker(undefined)}
          onSelect={(event) => {
            setKnownEvents((known) => ({ ...known, [event.id]: event }));
            updateComparison({ [picker]: event.id, page: 1 });
            setPicker(undefined);
          }} />
      )}
      <div className="ui-flex ui-flex-wrap ui-gap-3">
        <Button variant="outline" className="min-h-control-lg" disabled={!ready}
          onClick={() => updateComparison({ a: b, b: a, page: 1 })}>
          <ArrowLeftRight className="size-ext-16" aria-hidden="true" /> Swap events
        </Button>
        <Button variant="secondary" className="min-h-control-lg" disabled={!ready || loading} onClick={refresh}>
          <RefreshCw className="size-ext-16" aria-hidden="true" /> Refresh
        </Button>
      </div>
      {report && data && (['a', 'b'] as const).map((slot) => {
        const event = report.events[slot];
        const starts = Date.parse(event.starts_at);
        const upcoming = starts > data.updated;
        const live = starts <= data.updated && data.updated < Date.parse(event.ends_at);
        const pending = event.status === 'published';
        const missing = basis === 'checked_in' && !event.has_check_ins;
        if (!pending && !missing) return null;
        const showStart = upcoming && missing;
        return (
          <Alert key={slot} tone="warning" title={`Event ${slot.toUpperCase()} · ${event.title}`}
            className="@container/compare-warning">
            <div className="ui-flex flex-col ui-items-start ui-gap-3 @3xl/compare-warning:flex-row">
              <div className="min-w-0 flex-1">
                {showStart ? `No check-ins yet. This event starts on ${displayDayInVietnamTime(event.starts_at)}. ` : (
                  <>
                    {live && pending && 'This event is in progress. '}
                    {missing && 'No attendee check-ins recorded. Attendance may be incomplete. '}
                  </>
                )}
                {pending && 'Results may change. Refresh to see the latest counts.'}
              </div>
              {showStart && (
                <Button className="max-w-full" variant="outline" size="lg" onClick={() => {
                  changeBasis('registered');
                  basisSelect.current?.focus();
                }}>
                  Switch to Registered
                </Button>
              )}
            </div>
          </Alert>
        );
      })}
      {ready && (
        <Card className="min-w-0 p-6 sm:p-7">
          <Tabs value={segment} onValueChange={(value) => updateComparison({ segment: value as Segment, page: 1 })}>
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
                onPageChange={changePage}
              >
                {loading && <LoadingState label="Comparing events…" />}
                {error && (
                  <Alert tone="destructive" title="Could not compare events"
                    action={<Button variant="outline" onClick={refresh}>Retry</Button>}>
                    {error}
                  </Alert>
                )}
                {report && <ComparisonList report={report} onPage={changePage} />}
              </PaginatedList>
            </TabsContent>
          </Tabs>
        </Card>
      )}
    </AdminPage>
  );
}
