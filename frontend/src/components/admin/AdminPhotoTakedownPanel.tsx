import { useCallback, useEffect, useRef, useState } from 'react';
import { Check, XCircle } from 'lucide-react';
import { useEventStream } from '../../hooks/useEventStream';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { LoadingState } from '../ui/Feedback';
import { SelectField, TextareaField } from '../ui/FormFields';
import { Pagination } from '../ui/Pagination';
import { StatusPill } from '../ui/StatusPill';
import {
  listAdminPhotoTakedowns,
  resolveAdminPhotoTakedown,
  type PhotoTakedownDecision,
  type PhotoTakedownFilterStatus,
} from '../../lib/eventPhotosApi';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { formatEventDateTime } from '../../lib/format';
import type { StatusTone } from '../../lib/statusTone';
import type { AdminPhotoTakedownListView } from '../../types/api';

const PAGE_SIZE = 20;

const takedownStatusTone: Record<string, StatusTone> = {
  pending: 'warning',
  approved_removed: 'done',
  dismissed: 'neutral',
};

const takedownStatusLabel: Record<string, string> = {
  pending: 'Pending review',
  approved_removed: 'Removed',
  dismissed: 'Dismissed',
};

export interface AdminPhotoTakedownPanelProps {
  eventId: string;
  refreshKey: number;
  onResolved: () => void;
}

export function AdminPhotoTakedownPanel({
  eventId,
  refreshKey,
  onResolved,
}: AdminPhotoTakedownPanelProps) {
  const [statusFilter, setStatusFilter] = useState<PhotoTakedownFilterStatus>('pending');
  const [page, setPage] = useState(1);
  const [data, setData] = useState<AdminPhotoTakedownListView | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [notesById, setNotesById] = useState<Record<string, string>>({});
  const [resolvingId, setResolvingId] = useState<string | null>(null);
  const [resolveError, setResolveError] = useState<string | null>(null);
  const [resolveNotice, setResolveNotice] = useState<string | null>(null);
  const dataRef = useRef(data);
  useEffect(() => {
    dataRef.current = data;
  }, [data]);

  const loadTakedowns = useCallback(
    async (signal?: AbortSignal, silent = false) => {
      const skipSpinner = silent && dataRef.current !== null;
      if (!skipSpinner) {
        setLoading(true);
        setError(null);
      }
      try {
        const res = await listAdminPhotoTakedowns(
          eventId,
          { status: statusFilter, page, pageSize: PAGE_SIZE },
          signal,
        );
        if (signal?.aborted) return;
        setData(res);
        setError(null);
      } catch (err) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (signal?.aborted) return;
        if (!skipSpinner) setError(getFriendlyErrorMessage(err));
      } finally {
        if (!signal?.aborted && !skipSpinner) {
          setLoading(false);
        }
      }
    },
    [eventId, page, statusFilter],
  );

  useEffect(() => {
    const controller = new AbortController();
    Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadTakedowns(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadTakedowns, refreshKey]);

  useEventStream({
    module: 'realtime.event_resources',
    topics: [`event:${eventId}:photos`],
    onEvent: () => void loadTakedowns(undefined, true),
    onResync: () => void loadTakedowns(undefined, true),
  });

  const handleResolve = async (requestId: string, decision: PhotoTakedownDecision) => {
    if (resolvingId) return;
    setResolvingId(requestId);
    setResolveError(null);
    setResolveNotice(null);
    try {
      await resolveAdminPhotoTakedown(eventId, requestId, decision, notesById[requestId] ?? '');
      setResolveNotice(
        decision === 'approve_remove'
          ? 'Removal request approved. The photo is now hidden and queued for purge.'
          : 'Removal request dismissed.',
      );
      await loadTakedowns();
      onResolved();
    } catch (err) {
      setResolveError(getFriendlyErrorMessage(err));
    } finally {
      setResolvingId(null);
    }
  };

  const totalPages = data
    ? Math.max(1, Math.ceil(data.total / Math.max(1, data.page_size)))
    : 1;

  return (
    <Card className="ui-flex ui-flex-col ui-gap-4">
      <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-3">
        <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
          <h3 className="ui-m-0 text-base font-semibold text-text-strong">
            Removal requests
          </h3>
          {data && data.pending_count > 0 ? (
            <Badge tone="destructive">{data.pending_count} pending</Badge>
          ) : (
            <Badge tone="neutral">0 pending</Badge>
          )}
        </div>

        <div className="w-full sm:w-56">
          <SelectField
            id="takedown-status-filter"
            label="Filter status"
            value={statusFilter}
            onChange={(e) => {
              setStatusFilter(e.target.value as PhotoTakedownFilterStatus);
              setPage(1);
            }}
          >
            <option value="pending">Pending review</option>
            <option value="approved_removed">Removed</option>
            <option value="dismissed">Dismissed</option>
            <option value="all">All requests</option>
          </SelectField>
        </div>
      </div>

      {resolveNotice ? <Alert tone="success">{resolveNotice}</Alert> : null}
      {resolveError ? <Alert tone="destructive">{resolveError}</Alert> : null}
      {error ? (
        <Alert
          tone="destructive"
          action={
            <Button type="button" size="sm" variant="outline" onClick={() => void loadTakedowns()}>
              Retry
            </Button>
          }
        >
          {error}
        </Alert>
      ) : null}

      {loading && !data ? <LoadingState label="Loading removal requests…" /> : null}

      {!loading && data && data.items.length === 0 ? (
        <p className="ui-m-0 ui-text-sm text-text-muted">
          No removal requests match this filter.
        </p>
      ) : null}

      {data && data.items.length > 0 ? (
        <ul className="ui-m-0 list-none p-0 ui-flex ui-flex-col ui-gap-3">
          {data.items.map((req) => {
            const isPending = req.status === 'pending';
            const isBusy = resolvingId === req.id;
            return (
              <li
                key={req.id}
                className="ui-flex ui-flex-col ui-gap-3 rounded-md border border-solid border-border-hairline bg-surface-muted p-4"
              >
                <div className="ui-flex ui-flex-wrap ui-items-start ui-gap-3">
                  <img
                    src={req.photo_thumb_url}
                    alt={req.photo_caption || 'Requested photo thumbnail'}
                    width={96}
                    height={72}
                    loading="lazy"
                    decoding="async"
                    className="aspect-[4/3] w-24 shrink-0 rounded-sm object-cover bg-surface-hover"
                  />
                  <div className="min-w-0 ui-flex-1 ui-flex ui-flex-col ui-gap-1">
                    <div className="ui-flex ui-flex-wrap ui-items-center ui-justify-between ui-gap-2">
                      <span className="ui-text-sm ui-font-semibold text-text-strong">
                        {req.requester_name}
                      </span>
                      <StatusPill tone={takedownStatusTone[req.status] ?? 'neutral'}>
                        {takedownStatusLabel[req.status] ?? req.status}
                      </StatusPill>
                    </div>
                    <span className="ui-text-xs text-text-subtle">
                      Submitted {formatEventDateTime(req.created_at)} · Photo status: {req.photo_status}
                    </span>
                    <p className="ui-m-0 mt-1 ui-text-sm text-text-default wrap-anywhere">
                      {req.reason}
                    </p>
                    {req.resolution_note ? (
                      <p className="ui-m-0 mt-1 ui-text-xs text-text-muted wrap-anywhere">
                        Organizer note: {req.resolution_note}
                      </p>
                    ) : null}
                  </div>
                </div>

                {isPending ? (
                  <div className="ui-flex ui-flex-col ui-gap-3 border-t border-solid border-border-hairline pt-3">
                    <TextareaField
                      id={`takedown-note-${req.id}`}
                      label="Resolution note (optional)"
                      rows={2}
                      maxLength={500}
                      value={notesById[req.id] ?? ''}
                      disabled={isBusy}
                      placeholder="Optional context for audit records (up to 500 characters)"
                      onChange={(e) =>
                        setNotesById((prev) => ({ ...prev, [req.id]: e.target.value }))
                      }
                    />
                    <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                      <Button
                        type="button"
                        size="sm"
                        variant="destructive"
                        loading={isBusy}
                        disabled={resolvingId !== null}
                        onClick={() => void handleResolve(req.id, 'approve_remove')}
                      >
                        <Check size={14} aria-hidden="true" />
                        Approve &amp; remove
                      </Button>
                      <Button
                        type="button"
                        size="sm"
                        variant="outline"
                        disabled={resolvingId !== null}
                        onClick={() => void handleResolve(req.id, 'dismiss')}
                      >
                        <XCircle size={14} aria-hidden="true" />
                        Dismiss
                      </Button>
                    </div>
                  </div>
                ) : null}
              </li>
            );
          })}
        </ul>
      ) : null}

      {data && totalPages > 1 ? (
        <Pagination
          meta={{
            page: data.page,
            page_size: data.page_size,
            total_items: data.total,
            total_pages: totalPages,
          }}
          onPageChange={setPage}
        />
      ) : null}
    </Card>
  );
}
