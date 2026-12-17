import { useEffect, useRef, useState } from 'react';
import { Calendar } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { downloadSessionIcs } from '../../lib/calendarIcs';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatClockTime } from '../../lib/eventFormat';
import type { AgendaItemView, ListResponse, PublicProgramItemView } from '../../types/api';

interface AgendaListProps {
  eventId: string;
  program: ListResponse<PublicProgramItemView> | null;
  agendaItems?: AgendaItemView[];
  loading: boolean;
  error: string | null;
  onRetry: () => void;
  /** Offer per-talk calendar files (only useful before the event starts). */
  allowCalendarExport?: boolean;
}

interface AgendaEntry {
  key: string;
  submissionId?: string;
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
      submissionId: item.submission_id,
      sortAt: item.session_starts_at ? Date.parse(item.session_starts_at) : Number.POSITIVE_INFINITY,
      startsAt: item.session_starts_at,
      endsAt: item.session_ends_at,
      title: item.topic_title,
    })),
  ];
  return entries.sort((a, b) => a.sortAt - b.sortAt);
}

/** Public agenda: one line per slot, time then title, with optional per-talk .ics export. */
export function AgendaList({
  eventId,
  program,
  agendaItems = [],
  loading,
  error,
  onRetry,
  allowCalendarExport = true,
}: AgendaListProps) {
  const [downloadingId, setDownloadingId] = useState<string | null>(null);
  const [downloadError, setDownloadError] = useState<string | null>(null);
  const abortRef = useRef<AbortController | null>(null);

  useEffect(() => {
    return () => {
      abortRef.current?.abort();
    };
  }, []);

  const handleDownloadTalk = async (submissionId: string) => {
    if (!eventId || downloadingId) return;
    abortRef.current?.abort();
    const controller = new AbortController();
    abortRef.current = controller;
    setDownloadingId(submissionId);
    setDownloadError(null);
    try {
      await downloadSessionIcs(eventId, submissionId, controller.signal);
    } catch (err) {
      if (!(err instanceof DOMException && err.name === 'AbortError')) {
        setDownloadError(getFriendlyErrorMessage(err));
      }
    } finally {
      if (!controller.signal.aborted) {
        setDownloadingId(null);
      }
    }
  };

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
    <div className="ui-flex ui-flex-col ui-gap-3">
      {downloadError ? <Alert tone="destructive">{downloadError}</Alert> : null}
      <ol className="ui-m-0 list-none divide-y divide-border-hairline border-0 border-y border-solid border-border-hairline p-0" data-slot="agenda-list">
        {mergeAgenda(program?.data ?? [], agendaItems).map((entry) => {
          const canExportSession = Boolean(allowCalendarExport && eventId && entry.submissionId && entry.startsAt && entry.endsAt);
          return (
            <li
              key={entry.key}
              className="grid grid-cols-1 ui-items-center gap-2 py-4 sm:grid-cols-[var(--spacing-ext-188)_minmax(0,1fr)_auto] sm:gap-6"
              data-slot="agenda-row"
            >
              <span className="text-sm font-semibold tabular-nums text-text-strong">
                {entry.startsAt && entry.endsAt ? (
                  <>
                    {formatClockTime(entry.startsAt)}
                    <span className="text-text-muted"> – {formatClockTime(entry.endsAt)}</span>
                  </>
                ) : (
                  <span className="text-text-muted">TBA</span>
                )}
              </span>
              <h3 className="ui-m-0 break-words text-base font-semibold leading-heading text-text-strong">
                {entry.title}
              </h3>
              {canExportSession ? (
                <div className="sm:justify-self-end">
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    loading={downloadingId === entry.submissionId}
                    aria-label={`Download .ics for talk: ${entry.title}`}
                    onClick={() => void handleDownloadTalk(entry.submissionId!)}
                  >
                    <Calendar className="size-ext-16" aria-hidden="true" />
                    Add talk (.ics)
                  </Button>
                </div>
              ) : null}
            </li>
          );
        })}
      </ol>
    </div>
  );
}
