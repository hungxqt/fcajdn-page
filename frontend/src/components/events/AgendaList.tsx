import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Card } from '../ui/Card';
import { formatEventTime } from '../../lib/eventFormat';
import type { AgendaItemView, ListResponse, PublicProgramItemView } from '../../types/api';

interface AgendaListProps {
  eventId: string;
  program: ListResponse<PublicProgramItemView> | null;
  agendaItems?: AgendaItemView[];
  loading: boolean;
  error: string | null;
  onRetry: () => void;
}

interface AgendaEntry {
  key: string;
  sortAt: number;
  startsAt?: string | null;
  endsAt?: string | null;
  title: string;
}

/** Admin slots and scheduled talks in one list by start time; unscheduled talks go last. */
function mergeAgenda(program: PublicProgramItemView[], agendaItems: AgendaItemView[]): AgendaEntry[] {
  const entries: AgendaEntry[] = [
    ...agendaItems.map((item) => ({
      key: `admin-${item.id}`,
      sortAt: Date.parse(item.starts_at),
      startsAt: item.starts_at,
      endsAt: item.ends_at,
      title: item.title,
    })),
    ...program.map((item) => ({
      key: item.submission_id,
      sortAt: item.session_starts_at ? Date.parse(item.session_starts_at) : Number.POSITIVE_INFINITY,
      startsAt: item.session_starts_at,
      endsAt: item.session_ends_at,
      title: item.topic_title,
    })),
  ];
  return entries.sort((a, b) => a.sortAt - b.sortAt);
}

/** Public agenda: one line per slot, time then title. */
export function AgendaList({ program, agendaItems = [], loading, error, onRetry }: AgendaListProps) {
  if (loading && !program) {
    return (
      <div className="ui-flex ui-flex-col ui-gap-4" aria-label="Loading agenda">
        {[0, 1].map((item) => (
          <div key={item} className="h-16 animate-pulse rounded-md bg-surface-muted motion-reduce:animate-none" />
        ))}
      </div>
    );
  }

  if (error) {
    return (
      <Alert tone="destructive">
        <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
          <span>{error}</span>
          <Button variant="outline" size="sm" onClick={onRetry}>Reload</Button>
        </div>
      </Alert>
    );
  }

  if ((!program || program.data.length === 0) && agendaItems.length === 0) {
    return <p className="ui-m-0 text-text-muted">The agenda will be announced soon.</p>;
  }

  return (
    <Card>
      <ol className="ui-m-0 list-none divide-y divide-border-hairline p-0" data-slot="agenda-list">
        {mergeAgenda(program?.data ?? [], agendaItems).map((entry) => (
          <li
            key={entry.key}
            className="grid grid-cols-1 ui-items-center gap-1 py-4 first:pt-0 last:pb-0 sm:grid-cols-[var(--spacing-ext-220)_minmax(0,1fr)] sm:gap-6"
            data-slot="agenda-row"
          >
            <span className="font-mono text-base font-semibold tabular-nums text-text-strong">
              {entry.startsAt && entry.endsAt ? (
                <>
                  {formatEventTime(entry.startsAt)}
                  <span className="text-text-muted"> – {formatEventTime(entry.endsAt)}</span>
                </>
              ) : (
                <span className="text-text-muted">TBA</span>
              )}
            </span>
            <h3 className="ui-m-0 break-words text-lg font-semibold leading-heading tracking-heading text-text-strong">
              {entry.title}
            </h3>
          </li>
        ))}
      </ol>
    </Card>
  );
}
