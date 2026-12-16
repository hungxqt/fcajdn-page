import { useCallback, useEffect, useRef, useState } from 'react';
import { Archive, ExternalLink, Pencil, Plus, RotateCcw, Star } from 'lucide-react';
import { Link } from 'react-router-dom';
import { useEventStream } from '../../hooks/useEventStream';
import { AdminResourceEditorDialog } from '../resources/AdminResourceEditorDialog';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { EmptyState, LoadingState } from '../ui/Feedback';
import { StatusPill } from '../ui/StatusPill';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { listAdminResources, updateAdminResource } from '../../lib/resourcesApi';
import type { StatusTone } from '../../lib/statusTone';
import { toSafeHttpsHref } from '../../lib/validation';
import type { AdminCuratedResourceView, AdminEventView, ResourceHealthStatus } from '../../types/api';

function healthTone(health: ResourceHealthStatus): StatusTone {
  switch (health) {
    case 'healthy':
      return 'success';
    case 'needs_review':
    case 'outdated':
      return 'warning';
    case 'broken':
      return 'error';
  }
}

export function AdminEventResourcesTab({
  event,
  isGlobalAdmin,
}: {
  event: AdminEventView;
  isGlobalAdmin: boolean;
}) {
  const [items, setItems] = useState<AdminCuratedResourceView[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [editorOpen, setEditorOpen] = useState(false);
  const [editing, setEditing] = useState<AdminCuratedResourceView | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);
  const hasLoadedRef = useRef(false);

  const load = useCallback(async (signal?: AbortSignal, silent = false) => {
    const skipSpinner = silent && hasLoadedRef.current;
    if (!skipSpinner) {
      setLoading(true);
      setError(null);
    }
    try {
      const res = await listAdminResources(
        { event_id: event.id, status: 'all', page_size: 50 },
        signal,
      );
      if (!signal?.aborted) {
        setItems(Array.isArray(res?.data) ? res.data : []);
        setError(null);
        hasLoadedRef.current = true;
      }
    } catch (err) {
      if (!signal?.aborted && !skipSpinner) {
        setError(getFriendlyErrorMessage(err));
      }
    } finally {
      if (!signal?.aborted && !skipSpinner) setLoading(false);
    }
  }, [event.id]);

  useEffect(() => {
    const controller = new AbortController();
    void Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void load(controller.signal);
      }
    });
    return () => controller.abort();
  }, [load]);

  useEventStream({
    module: 'realtime.event_resources',
    topics: [`event:${event.id}:resources`, 'public:resources'],
    onEvent: () => void load(undefined, true),
    onResync: () => void load(undefined, true),
  });

  const handleSaved = (saved: AdminCuratedResourceView, created: boolean) => {
    setItems((prev) =>
      created ? [saved, ...prev] : prev.map((row) => (row.id === saved.id ? saved : row)),
    );
  };

  const handleArchiveToggle = async (item: AdminCuratedResourceView) => {
    setBusyId(item.id);
    setError(null);
    try {
      const nextStatus = item.status === 'published' ? 'archived' : 'published';
      const updated = await updateAdminResource(item.id, { status: nextStatus });
      setItems((prev) => prev.map((row) => (row.id === updated.id ? updated : row)));
    } catch (err) {
      setError(getFriendlyErrorMessage(err));
    } finally {
      setBusyId(null);
    }
  };

  return (
    <Card className="ui-flex flex-col gap-4">
      <div className="ui-flex flex-wrap items-start justify-between gap-3">
        <div>
          <h2 className="section-title mb-1">Supplemental event resources</h2>
          <p className="ui-m-0 text-sm text-subtle">
            Curate workshop guides, reference documentation, and companion links indexed in the public{' '}
            <Link to={`/resources?event_id=${encodeURIComponent(event.id)}`} className="underline underline-offset-4">
              Resource Library
            </Link>.
          </p>
        </div>
        <Button
          type="button"
          size="sm"
          onClick={() => {
            setEditing(null);
            setEditorOpen(true);
          }}
        >
          <Plus size={14} aria-hidden="true" />
          Add event resource
        </Button>
      </div>

      {error ? <Alert tone="destructive">{error}</Alert> : null}

      {loading ? (
        <LoadingState label="Loading event resources..." />
      ) : items.length === 0 ? (
        <EmptyState
          title="No curated event resources yet"
          description="Add workshop guides or helpful follow-up links specific to this event."
        />
      ) : (
        <ul className="ui-m-0 list-none divide-y divide-border-hairline p-0">
          {items.map((item) => {
            const safeUrl = toSafeHttpsHref(item.url, 1024);
            const isBusy = busyId === item.id;
            return (
              <li
                key={item.id}
                className="ui-flex flex-wrap items-start justify-between gap-3 py-3 first:pt-0 last:pb-0"
              >
                <div className="min-w-0 flex-1">
                  <div className="ui-flex flex-wrap items-center gap-2">
                    <span className="font-medium text-text-strong">{item.title}</span>
                    <Badge tone="neutral">{item.resource_kind}</Badge>
                    {item.is_featured ? (
                      <Badge tone="ink">
                        <Star size={11} aria-hidden="true" />
                        Featured
                      </Badge>
                    ) : null}
                    <StatusPill tone={healthTone(item.health_status)}>
                      {item.health_status}
                    </StatusPill>
                    {item.status === 'archived' ? <Badge tone="outline">Archived</Badge> : null}
                  </div>
                  {item.description ? (
                    <p className="ui-m-0 mt-1 text-xs text-text-muted">{item.description}</p>
                  ) : null}
                  {safeUrl ? (
                    <a
                      href={safeUrl}
                      target="_blank"
                      rel="noopener noreferrer"
                      className="ui-inline-flex mt-1 items-center gap-1 text-xs text-text-muted underline underline-offset-4 hover:text-text-strong"
                    >
                      {safeUrl}
                      <ExternalLink size={11} aria-hidden="true" />
                    </a>
                  ) : null}
                </div>

                <div className="ui-flex items-center gap-2">
                  <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    disabled={isBusy}
                    onClick={() => {
                      setEditing(item);
                      setEditorOpen(true);
                    }}
                  >
                    <Pencil size={13} aria-hidden="true" />
                    Edit
                  </Button>
                  <Button
                    type="button"
                    size="sm"
                    variant="outline"
                    disabled={isBusy}
                    loading={isBusy}
                    onClick={() => void handleArchiveToggle(item)}
                  >
                    {item.status === 'published' ? (
                      <>
                        <Archive size={13} aria-hidden="true" />
                        Archive
                      </>
                    ) : (
                      <>
                        <RotateCcw size={13} aria-hidden="true" />
                        Restore
                      </>
                    )}
                  </Button>
                </div>
              </li>
            );
          })}
        </ul>
      )}

      <AdminResourceEditorDialog
        open={editorOpen}
        editing={editing}
        lockedEventId={event.id}
        lockedEventTitle={event.title}
        isGlobalAdmin={isGlobalAdmin}
        onClose={() => setEditorOpen(false)}
        onSaved={handleSaved}
      />
    </Card>
  );
}
