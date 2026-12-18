import { useCallback, useEffect, useRef, useState } from 'react';
import { AdminPage, AdminPageHeader, AdminTableRegion } from '../../components/admin/AdminPage';
import { useEventStream } from '../../hooks/useEventStream';
import { useAdminMobileLayout } from '../../components/admin/useAdminMobileLayout';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { Input } from '../../components/ui/Input';
import { NativeSelect } from '../../components/ui/NativeSelect';
import { PaginatedList } from '../../components/ui/PaginatedList';
import { apiFetch } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { displayDayInVietnamTime } from '../../lib/format';
import { hasMinSearchTermLength } from '../../lib/search';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { ListResponse } from '../../types/api';

const PAGE_SIZE = 20;
const METRICS = [
  ['cancelled_after_approval', 'Cancellations after approval'],
  ['admin_revoked', 'Admin revokes'],
  ['no_shows', 'No-shows'],
] as const;
const OUTCOMES = {
  no_show: 'No-show',
  cancelled_after_approval: 'Cancelled after approval',
  revoked: 'Revoked',
  participated: 'Participated',
};

interface TrackingEvent {
  event_id: string;
  title: string;
  participation_type: 'attendee' | 'speaker';
  starts_at: string;
  outcome: keyof typeof OUTCOMES;
}

interface TrackingRow {
  id: string;
  name: string;
  email: string;
  cancelled_after_approval: number;
  admin_revoked: number;
  no_shows: number;
  last_events: TrackingEvent[];
  problem_events: TrackingEvent[];
}

function TrackingEvents({ events }: { events: TrackingEvent[] }) {
  return (
    <ul className="m-0 grid min-w-0 list-none gap-1 p-0">
      {events.map((event, index) => (
        <li key={`${event.event_id}-${event.participation_type}-${index}`} className="flex min-w-0 items-center gap-1.5">
          <span className="min-w-0 flex-1 truncate text-sm font-medium" title={event.title}>{event.title}</span>
          <span className="sr-only">{event.participation_type}</span>
          <Badge className="shrink-0 whitespace-nowrap px-1.5 py-0" tone={event.outcome === 'participated' ? 'neutral' : 'destructive'}>
            {OUTCOMES[event.outcome]}
          </Badge>
          <time className="shrink-0 whitespace-nowrap text-xs text-text-muted tabular-nums" dateTime={event.starts_at}>
            {displayDayInVietnamTime(event.starts_at)}
          </time>
        </li>
      ))}
    </ul>
  );
}

function TrackingHistory({ row }: { row: TrackingRow }) {
  return (
    <>
      {row.problem_events.length > 0 ? <TrackingEvents events={row.problem_events} /> : null}
      {row.last_events.length > 0 ? (
        <details className="mt-1">
          <summary className="w-fit cursor-pointer rounded-sm py-1 text-xs font-medium text-text-muted focus-visible:shadow-focus">
            Last 5 events
          </summary>
          <div className="mt-1"><TrackingEvents events={row.last_events} /></div>
        </details>
      ) : null}
    </>
  );
}

function TrackingCount({ value }: { value: number }) {
  return <span className={`tabular-nums ${value > 0 ? 'font-semibold text-text-strong' : 'text-text-muted'}`}>{value}</span>;
}

export function AdminParticipationTrackingPage() {
  useDocumentTitle('Participation tracking');
  const mobile = useAdminMobileLayout();
  const [result, setResult] = useState<ListResponse<TrackingRow> | null>(null);
  const [query, setQuery] = useState('');
  const [sort, setSort] = useState('-cancelled_after_approval');
  const [includeWithoutIssues, setIncludeWithoutIssues] = useState(false);
  const [page, setPage] = useState(1);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const resultRef = useRef(result);
  useEffect(() => {
    resultRef.current = result;
  }, [result]);
  const silentControllerRef = useRef<AbortController | null>(null);

  useEffect(() => {
    const controller = new AbortController();
    const timer = window.setTimeout(() => {
      setLoading(true);
      setError(null);
      void apiFetch<ListResponse<TrackingRow>>('/api/v1/admin/participation-tracking', {
        query: {
          search: hasMinSearchTermLength(query) ? query.trim() : undefined,
          sort,
          include_without_issues: includeWithoutIssues || undefined,
          page,
          page_size: PAGE_SIZE,
        },
        signal: controller.signal,
      }).then((response) => {
        if (!controller.signal.aborted) setResult(response);
      }).catch((reason) => {
        if (!controller.signal.aborted) setError(getFriendlyErrorMessage(reason));
      }).finally(() => {
        if (!controller.signal.aborted) setLoading(false);
      });
    }, 250);
    return () => {
      window.clearTimeout(timer);
      controller.abort();
      silentControllerRef.current?.abort();
    };
  }, [includeWithoutIssues, page, query, sort]);

  const reloadSilent = useCallback(() => {
    if (!resultRef.current) return;
    silentControllerRef.current?.abort();
    const controller = new AbortController();
    silentControllerRef.current = controller;
    void apiFetch<ListResponse<TrackingRow>>('/api/v1/admin/participation-tracking', {
      query: {
        search: hasMinSearchTermLength(query) ? query.trim() : undefined,
        sort,
        include_without_issues: includeWithoutIssues || undefined,
        page,
        page_size: PAGE_SIZE,
      },
      signal: controller.signal,
    })
      .then((response) => {
        if (!controller.signal.aborted) {
          setResult(response);
          setError(null);
        }
      })
      .catch(() => {
        // Ignore silent background sync errors.
      })
      .finally(() => {
        if (silentControllerRef.current === controller) {
          silentControllerRef.current = null;
        }
      });
  }, [includeWithoutIssues, page, query, sort]);

  useEventStream({
    module: 'realtime.review_queue',
    topics: ['admin:registrations'],
    onEvent: reloadSilent,
    onResync: reloadSilent,
  });

  useEventStream({
    module: 'realtime.admin_dashboard',
    topics: ['admin:events'],
    onEvent: reloadSilent,
    onResync: reloadSilent,
  });

  useEventStream({
    module: 'realtime.analytics',
    topics: ['admin:analytics'],
    onEvent: reloadSilent,
    onResync: reloadSilent,
  });

  const changeIssueFilter = (checked: boolean) => {
    setPage(1);
    setIncludeWithoutIssues(checked);
  };
  const rows = result?.data ?? [];

  return (
    <AdminPage>
      <AdminPageHeader title="Participation tracking" description="Review cancellations after approval, admin revokes and no-shows." />
      <Card compact className="grid grid-cols-2 gap-3 p-3">
        <label className="flex min-w-0 flex-col gap-1">
          <span className="text-sm font-medium">Search people</span>
          <Input
            type="search" maxLength={100} value={query} placeholder="Name or email"
            onChange={(event) => { setPage(1); setQuery(event.target.value); }}
          />
        </label>
        <label className="flex min-w-0 flex-col gap-1">
          <span className="text-sm font-medium">Sort by</span>
          <NativeSelect className="min-w-0 truncate" value={sort}
            onChange={(event) => { setPage(1); setSort(event.target.value); }}>
            <option value="-cancelled_after_approval">Most cancellations</option>
            <option value="cancelled_after_approval">Fewest cancellations</option>
            <option value="-admin_revoked">Most admin revokes</option>
            <option value="admin_revoked">Fewest admin revokes</option>
            <option value="-no_shows">Most no-shows</option>
            <option value="no_shows">Fewest no-shows</option>
            <option value="name">Name</option>
          </NativeSelect>
        </label>
        <label className="col-span-2 flex min-h-11 w-fit items-center gap-2 text-sm">
          <input type="checkbox" className="size-4 accent-action-primary" checked={includeWithoutIssues}
            onChange={(event) => changeIssueFilter(event.target.checked)} />
          Include people without issues
        </label>
      </Card>
      <PaginatedList meta={!error ? result?.meta : undefined} onPageChange={setPage} buttonSize={mobile ? 'lg' : 'sm'}>
        {error ? (
          <Alert tone="destructive">{error}</Alert>
        ) : loading && !result ? (
          <LoadingState label="Loading participation history..." />
        ) : rows.length === 0 ? (
          <EmptyState title={includeWithoutIssues ? 'No people found' : 'No one has cancellations, revokes or no-shows.'}
            description={hasMinSearchTermLength(query) || includeWithoutIssues ? 'Try another name or email.' : undefined}
            action={!includeWithoutIssues ? (
              <Button size="lg" variant="outline" onClick={() => changeIssueFilter(true)}>Include everyone</Button>
            ) : undefined}
          />
        ) : mobile ? (
          <div className="grid gap-2" aria-busy={loading}>
            {rows.map((row) => (
              <article key={row.id} className="min-w-0 rounded-md border border-solid border-border-hairline bg-surface-base p-3">
                <h2 className="m-0 truncate text-sm font-semibold text-text-strong" title={row.name}>{row.name}</h2>
                <div className="truncate text-xs text-text-muted" title={row.email}>{row.email}</div>
                <dl className="my-2 grid grid-cols-3 gap-2 border-y border-border-hairline py-2">
                  {METRICS.map(([key, label]) => (
                    <div key={key}>
                      <dt className="text-xs leading-tight text-text-muted">{label}</dt>
                      <dd className="m-0 text-sm"><TrackingCount value={row[key]} /></dd>
                    </div>
                  ))}
                </dl>
                <TrackingHistory row={row} />
              </article>
            ))}
          </div>
        ) : (
          <AdminTableRegion label="Participation history">
            <table className="w-full table-fixed border-collapse text-left text-sm" aria-busy={loading}>
              <thead>
                <tr className="border-b border-border-hairline">
                  <th scope="col" className="w-1/4 p-2">Person</th>
                  <th scope="col" className="w-28 p-2">{METRICS[0][1]}</th>
                  <th scope="col" className="w-20 p-2">{METRICS[1][1]}</th>
                  <th scope="col" className="w-20 p-2">{METRICS[2][1]}</th>
                  <th scope="col" className="p-2">Participation history</th>
                </tr>
              </thead>
              <tbody>
                {rows.map((row) => (
                  <tr key={row.id} className="border-b border-border-hairline align-top last:border-0">
                    <th scope="row" className="p-2">
                      <div className="truncate" title={row.name}>{row.name}</div>
                      <div className="truncate font-normal text-text-muted" title={row.email}>{row.email}</div>
                    </th>
                    {METRICS.map(([key]) => <td key={key} className="p-2"><TrackingCount value={row[key]} /></td>)}
                    <td className="p-2"><TrackingHistory row={row} /></td>
                  </tr>
                ))}
              </tbody>
            </table>
          </AdminTableRegion>
        )}
      </PaginatedList>
    </AdminPage>
  );
}
