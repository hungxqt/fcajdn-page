import { useEffect, useLayoutEffect, useRef, useState, type FormEvent } from 'react';
import { Archive, Layers, Plus } from 'lucide-react';
import { Link } from 'react-router-dom';
import { useEventStream } from '../../hooks/useEventStream';
import { AdminPage, AdminPageHeader } from '../../components/admin/AdminPage';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { TextareaField, TextInput } from '../../components/ui/FormFields';
import { PaginatedList } from '../../components/ui/PaginatedList';
import { createAdminSeries, listAdminSeries, updateAdminSeries } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { EventSeriesView } from '../../types/api';

const PAGE_SIZE = 10;

export function AdminSeriesPage() {
  useDocumentTitle('Event series management');
  const [series, setSeries] = useState<EventSeriesView[]>([]);
  const [page, setPage] = useState(1);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [slug, setSlug] = useState('');
  const [title, setTitle] = useState('');
  const [region, setRegion] = useState('');
  const [description, setDescription] = useState('');
  const [saving, setSaving] = useState(false);
  const [createOpen, setCreateOpen] = useState(false);
  const createForm = useRef<HTMLFormElement>(null);

  useEffect(() => {
    if (createOpen) createForm.current?.querySelector<HTMLInputElement>('input[name="title"]')?.focus();
  }, [createOpen]);

  const [streamRevision, setStreamRevision] = useState(0);
  const activeRequest = useRef<AbortController | null>(null);
  const hasLoaded = useRef(false);

  useLayoutEffect(() => {
    const controller = new AbortController();
    activeRequest.current = controller;
    const { signal } = controller;
    const silent = hasLoaded.current;

    void Promise.resolve().then(async () => {
      if (signal.aborted) return;
      if (!silent) {
        setLoading(true);
        setError(null);
      }
      try {
        const res = await listAdminSeries(signal);
        if (signal.aborted) return;
        const items = Array.isArray(res?.data) ? res.data : [];
        hasLoaded.current = true;
        setSeries(items);
        setPage((current) => Math.min(current, Math.max(1, Math.ceil(items.length / PAGE_SIZE))));
        if (!silent) setError(null);
      } catch (err) {
        if (!signal.aborted && !silent && !(err instanceof DOMException && err.name === 'AbortError')) {
          setError(getFriendlyErrorMessage(err));
        }
      } finally {
        if (!signal.aborted && !silent) setLoading(false);
        if (activeRequest.current === controller) activeRequest.current = null;
      }
    });

    return () => {
      controller.abort();
      if (activeRequest.current === controller) activeRequest.current = null;
    };
  }, [streamRevision]);

  const reloadFromStream = () => setStreamRevision((value) => value + 1);
  useEventStream({
    module: 'realtime.public_events',
    topics: ['public:series'],
    onEvent: reloadFromStream,
    onResync: reloadFromStream,
  });

  const applyLocalUpdate = (update: (items: EventSeriesView[]) => EventSeriesView[]) => {
    if (activeRequest.current) {
      activeRequest.current.abort();
      reloadFromStream();
    }
    setSeries(update);
  };

  const handleCreate = async (e: FormEvent) => {
    e.preventDefault();
    if (!slug.trim() || !title.trim() || saving) return;
    setSaving(true);
    setError(null);
    try {
      const created = await createAdminSeries({
        slug: slug.trim().toLowerCase(),
        title: title.trim(),
        region: region.trim() || null,
        description: description.trim() || null,
      });
      applyLocalUpdate((prev) => [created, ...prev.filter((item) => item.id !== created.id)]);
      setPage(1);
      setSlug('');
      setTitle('');
      setRegion('');
      setDescription('');
    } catch (err) {
      setError(getFriendlyErrorMessage(err));
    } finally {
      setSaving(false);
    }
  };

  const handleToggleArchive = async (item: EventSeriesView) => {
    try {
      const updated = await updateAdminSeries(item.id, { is_archived: !item.is_archived });
      applyLocalUpdate((prev) => prev.map((item) => (item.id === updated.id ? updated : item)));
    } catch (err) {
      setError(getFriendlyErrorMessage(err));
    }
  };

  return (
    <AdminPage>
      <AdminPageHeader
        title="Event series & chapters"
        description="Organize recurring community tracks and enable series-level email subscriptions and .ics feeds."
        actions={
          <Button type="button" aria-expanded={createOpen} aria-controls="admin-series-create" onClick={() => setCreateOpen((open) => !open)}>
            <Plus className="size-ext-16" aria-hidden="true" />
            Create event series
          </Button>
        }
      />

      {error ? <Alert tone="destructive">{error}</Alert> : null}

      <div id="admin-series-create" hidden={!createOpen}>
        <Card compact>
          <form ref={createForm} className="form-stack" onSubmit={handleCreate} noValidate>
            <div className="grid grid-cols-1 ui-gap-4 sm:grid-cols-3">
              <TextInput
                id="admin-series-title"
                name="title"
                label="Series title"
                required
                placeholder="e.g. AWS User Group Da Nang"
                value={title}
                onChange={(e) => setTitle(e.target.value)}
              />
              <TextInput
                id="admin-series-slug"
                label="URL slug"
                required
                placeholder="aws-ug-danang"
                value={slug}
                onChange={(e) => setSlug(e.target.value)}
              />
              <TextInput
                id="admin-series-region"
                label="Region / Chapter (optional)"
                placeholder="Da Nang"
                value={region}
                onChange={(e) => setRegion(e.target.value)}
              />
            </div>
            <TextareaField
              id="admin-series-description"
              label="Description (optional)"
              rows={2}
              value={description}
              onChange={(e) => setDescription(e.target.value)}
            />
            <div className="ui-flex justify-end">
              <Button type="submit" loading={saving}>Create series</Button>
            </div>
          </form>
        </Card>
      </div>

      <Button asChild variant="outline" size="sm" className="self-start">
        <Link to="/admin/topic-bank">Moderate topic bank</Link>
      </Button>

      {loading ? (
        <LoadingState label="Loading event series..." />
      ) : series.length === 0 ? (
        <EmptyState title="No event series" description="Use Create event series to set up a recurring community track." />
      ) : (
        <div className="ui-flex ui-flex-col ui-gap-3">
          <PaginatedList
            meta={{ page, page_size: PAGE_SIZE, total_pages: Math.ceil(series.length / PAGE_SIZE), total_items: series.length }}
            onPageChange={setPage}
          >
            {series.slice((page - 1) * PAGE_SIZE, page * PAGE_SIZE).map((item) => (
              <Card compact key={item.id} className="ui-flex flex-wrap items-center justify-between gap-3">
                <div className="min-w-0 flex-1 basis-72">
                  <div className="ui-flex flex-wrap items-center gap-2">
                    <Layers className="size-ext-16" aria-hidden="true" />
                    <Link to={`/series/${encodeURIComponent(item.slug)}`} className="min-w-0 wrap-anywhere font-semibold text-text-strong underline">
                      {item.title}
                    </Link>
                    <Badge tone="outline" className="min-w-0 wrap-anywhere whitespace-normal">/{item.slug}</Badge>
                    {item.is_archived ? <Badge tone="destructive">Archived</Badge> : null}
                  </div>
                  <p className="ui-m-0 mt-1 text-xs text-text-muted tabular-nums">
                    {item.public_event_count} events ({item.upcoming_event_count} upcoming)
                    {item.region ? ` · ${item.region}` : ''}
                  </p>
                </div>
                <Button size="sm" variant="outline" onClick={() => void handleToggleArchive(item)}>
                  <Archive className="size-ext-16" aria-hidden="true" />
                  {item.is_archived ? 'Restore' : 'Archive'}
                </Button>
              </Card>
            ))}
          </PaginatedList>
        </div>
      )}
    </AdminPage>
  );
}
