import { useEffect, useState } from 'react';
import { Alert } from '../../components/ui/Alert';
import { Card } from '../../components/ui/Card';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { AdminPage, AdminPageHeader } from '../../components/admin/AdminPage';
import { NativeSelect } from '../../components/ui/NativeSelect';
import { apiFetch } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';

interface TrackingEvent {
  event_id: string;
  title: string;
  status: string;
  participation_type: 'attendee' | 'speaker';
  participation_status: string;
  starts_at: string;
  outcome: 'no_show' | 'cancelled_after_approval' | 'participated';
}
interface TrackingRow {
  id: string;
  name: string;
  email: string;
  cancelled_after_approval: number;
  admin_revoked: number;
  no_shows: number;
  last_events: TrackingEvent[];
}

export function AdminParticipationTrackingPage() {
  const [rows, setRows] = useState<TrackingRow[]>([]);
  const [query, setQuery] = useState('');
  const [sort, setSort] = useState('-cancelled_after_approval');
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    const controller = new AbortController();
    const timer = window.setTimeout(() => {
      setLoading(true);
      setError(null);
      void apiFetch<{ data: TrackingRow[] }>('/api/v1/admin/participation-tracking', {
        query: { search: query.trim() || undefined, sort }, signal: controller.signal,
      }).then((response) => setRows(response.data))
        .catch((reason) => { if (!(reason instanceof DOMException && reason.name === 'AbortError')) setError(getFriendlyErrorMessage(reason)); })
        .finally(() => { if (!controller.signal.aborted) setLoading(false); });
    }, 250);
    return () => { window.clearTimeout(timer); controller.abort(); };
  }, [query, sort]);

  return <AdminPage>
    <AdminPageHeader title="Participation tracking" description="Review post-approval cancellations and no-shows. This page is read-only." />
    <Card compact className="grid grid-cols-1 ui-gap-4 sm:grid-cols-2">
      <label className="ui-flex ui-flex-col ui-gap-2"><span className="text-sm font-medium">Search people</span><input className="min-h-control-lg rounded-md border border-solid border-border-default bg-surface-base px-3 text-base shadow-ring focus-visible:shadow-focus" value={query} onChange={(event) => setQuery(event.target.value)} placeholder="Name or email" /></label>
      <label className="ui-flex ui-flex-col ui-gap-2"><span className="text-sm font-medium">Sort by</span><NativeSelect value={sort} onChange={(event) => setSort(event.target.value)}><option value="-cancelled_after_approval">Most cancellations</option><option value="cancelled_after_approval">Fewest cancellations</option><option value="-no_shows">Most no-shows</option><option value="no_shows">Fewest no-shows</option><option value="name">Name</option></NativeSelect></label>
    </Card>
    {error ? <Alert tone="destructive">{error}</Alert> : null}
    {loading ? <LoadingState label="Loading participation history..." /> : rows.length === 0 ? <EmptyState title="No participation history found" description="Try another name or email." /> : <Card className="overflow-x-auto p-0"><table className="w-full border-collapse text-left text-sm"><thead><tr className="border-b border-border-hairline"><th className="p-4">Person</th><th className="p-4">Cancellations after approval</th><th className="p-4">Admin revokes</th><th className="p-4">No-shows</th><th className="p-4">Recent events</th></tr></thead><tbody>{rows.map((row) => <tr key={row.id} className="border-b border-border-hairline align-top last:border-0"><td className="p-4"><strong>{row.name}</strong><div className="break-all text-text-muted">{row.email}</div></td><td className="p-4 font-mono tabular-nums">{row.cancelled_after_approval}</td><td className="p-4 font-mono tabular-nums">{row.admin_revoked}</td><td className="p-4 font-mono tabular-nums">{row.no_shows}</td><td className="p-4"><ul className="ui-m-0 ui-flex list-none ui-flex-col ui-gap-2 p-0">{row.last_events.map((event, index) => <li key={`${event.event_id}-${event.participation_type}-${index}`}><span className="font-medium">{event.title}</span><span className="text-text-muted"> — {event.participation_type}, {event.outcome.replaceAll('_', ' ')}</span></li>)}</ul></td></tr>)}</tbody></table></Card>}
    <p className="text-xs text-text-muted">Tracking data is available only to active administrators and is not editable.</p>
  </AdminPage>;
}
