import type { SortingState } from '@tanstack/react-table';
import type { LegacyColumnDef as ColumnDef } from '@tanstack/react-table/legacy';
import { ChevronRight, Search } from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Link, useNavigate, useSearchParams } from 'react-router-dom';
import { DataTable } from '../../components/admin/data-table/DataTable';
import { ApplicantInspectorPanel } from '../../components/admin/workbench/ApplicantInspectorPanel';
import { ApprovalSplitWorkbench } from '../../components/admin/workbench/ApprovalSplitWorkbench';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { NativeSelect } from '../../components/ui/NativeSelect';
import { LiveStatusBadge } from '../../components/ui/LiveStatusBadge';
import { StatusBadge } from '../../components/ui/status-badge';
import { useEventStream } from '../../hooks/useEventStream';
import { apiFetch } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { computeEffectiveSubmissionStatus, formatEventDateTime, submissionStatusLabel } from '../../lib/format';
import { hasMinSearchTermLength } from '../../lib/search';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import type { AdminSpeakerSubmissionSummaryView, ListResponse } from '../../types/api';

function ProposalStatusBadge({ item, desktop }: { item: AdminSpeakerSubmissionSummaryView; desktop?: boolean }) {
  const effective = computeEffectiveSubmissionStatus(item.status, item.event.status, item.effective_status);
  let label = submissionStatusLabel(effective);
  if (item.event.status === 'completed') {
    if (item.status === 'pending') label = 'Event ended · proposal not reviewed';
    if (item.status === 'revision_requested') label = 'Event ended · changes requested';
  }

  const canceled = effective.includes('cancel');
  const past = effective.includes('completed') || effective.includes('expired');
  const tone = canceled ? 'badge-destructive' : past ? 'badge-outline' : 'badge-neutral';
  return (
    <StatusBadge
      status={item.status}
      effectiveStatus={item.effective_status}
      state={canceled ? 'canceled' : past ? 'past' : undefined}
      label={label}
      className={desktop ? `badge ${tone}` : undefined}
    />
  );
}

export function AdminReviewQueuePage() {
  useDocumentTitle('Speaker review queue');
  const navigate = useNavigate();
  const [searchParams, setSearchParams] = useSearchParams();
  const status = searchParams.get('status') || 'can_review';
  const sort = searchParams.get('sort') || 'submitted_at';
  const eventId = searchParams.get('event_id') || '';
  const qParam = searchParams.get('q') || '';
  const page = Math.max(1, Number(searchParams.get('page') || '1') || 1);
  const [searchInput, setSearchInput] = useState(qParam);
  const [syncedQParam, setSyncedQParam] = useState(qParam);
  if (qParam !== syncedQParam) {
    setSyncedQParam(qParam);
    if (searchInput.trim() !== qParam) setSearchInput(qParam);
  }
  const [result, setResult] = useState<ListResponse<AdminSpeakerSubmissionSummaryView> | null>(null);
  const [loading, setLoading] = useState(true);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [activeId, setActiveId] = useState<string | null>(null);
  const [drawerOpen, setDrawerOpen] = useState(false);
  const headingRef = useRef<HTMLHeadingElement>(null);
  const focusAfterPage = useRef<number | null>(null);
  const resultRef = useRef(result);
  useEffect(() => {
    resultRef.current = result;
  }, [result]);
  const silentControllerRef = useRef<AbortController | null>(null);

  useEffect(() => {
    const timer = window.setTimeout(() => {
      const trimmed = searchInput.trim();
      if (trimmed === qParam) return;
      if (trimmed.length > 0 && !hasMinSearchTermLength(trimmed)) return;
      focusAfterPage.current = null;
      const next = new URLSearchParams(searchParams);
      if (trimmed) next.set('q', trimmed); else next.delete('q');
      next.set('page', '1');
      setSearchParams(next, { replace: true });
    }, 300);
    return () => window.clearTimeout(timer);
  }, [qParam, searchInput, searchParams, setSearchParams]);

  useEffect(() => {
    const controller = new AbortController();
    void Promise.resolve().then(() => {
      if (controller.signal.aborted) return;
      setLoading(true);
      setErrorMsg(null);
      return apiFetch<ListResponse<AdminSpeakerSubmissionSummaryView>>('/api/v1/admin/speaker-submissions', {
        query: {
          event_id: eventId || undefined,
          reviewable: status === 'can_review' ? true : undefined,
          status: status === 'all' || status === 'can_review' ? undefined : status,
          q: hasMinSearchTermLength(qParam) ? qParam.trim() : undefined,
          sort,
          page,
          page_size: 20,
        },
        signal: controller.signal,
      });
    })
      .then((response) => { if (response && !controller.signal.aborted) setResult(response); })
      .catch((error) => { if (!(error instanceof DOMException && error.name === 'AbortError') && !controller.signal.aborted) setErrorMsg(getFriendlyErrorMessage(error)); })
      .finally(() => { if (!controller.signal.aborted) setLoading(false); });
    return () => {
      controller.abort();
      silentControllerRef.current?.abort();
    };
  }, [eventId, page, qParam, sort, status]);

  const reloadSilent = useCallback(() => {
    silentControllerRef.current?.abort();
    const controller = new AbortController();
    silentControllerRef.current = controller;
    void apiFetch<ListResponse<AdminSpeakerSubmissionSummaryView>>('/api/v1/admin/speaker-submissions', {
      query: {
        event_id: eventId || undefined,
        reviewable: status === 'can_review' ? true : undefined,
        status: status === 'all' || status === 'can_review' ? undefined : status,
        q: hasMinSearchTermLength(qParam) ? qParam.trim() : undefined,
        sort,
        page,
        page_size: 20,
      },
      signal: controller.signal,
    })
      .then((response) => {
        if (!controller.signal.aborted) {
          setResult(response);
          setErrorMsg(null);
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
  }, [eventId, page, qParam, sort, status]);

  useEventStream({
    module: 'realtime.review_queue',
    topics: ['admin:submissions', ...(eventId ? [`event:${eventId}:submissions`] : [])],
    onEvent: reloadSilent,
    onResync: reloadSilent,
  });

  useEffect(() => {
    if (loading || result?.meta.page !== page || focusAfterPage.current !== page) return;
    focusAfterPage.current = null;
    headingRef.current?.focus({ preventScroll: true });
    headingRef.current?.scrollIntoView?.({ block: 'start' });
  }, [loading, page, result]);

  const updateParam = (key: string, value: string) => {
    const next = new URLSearchParams(searchParams);
    if (value) next.set(key, value); else next.delete(key);
    if (key !== 'page') {
      focusAfterPage.current = null;
      next.set('page', '1');
    }
    setSearchParams(next);
  };

  const changePage = (nextPage: number) => {
    focusAfterPage.current = nextPage;
    updateParam('page', String(nextPage));
  };

  const rows = result?.data ?? [];
  const eventTitle = rows.find((row) => row.event.id === eventId)?.event.title;
  const active = rows.find((row) => row.id === activeId) ?? null;
  const activeIndex = active ? rows.findIndex((row) => row.id === active.id) : -1;
  const canReview = useCallback((item: AdminSpeakerSubmissionSummaryView) => (item.status === 'pending' || item.status === 'revision_requested') && item.event.status === 'published', []);
  const columns = useMemo<ColumnDef<AdminSpeakerSubmissionSummaryView>[]>(() => [
    { accessorKey: 'topic_title', header: 'Topic', enableSorting: false, cell: ({ row }) => <div className="max-w-72 whitespace-normal"><strong>{row.original.topic_title}</strong><div className="ui-mt-2 text-xs text-text-muted">{row.original.event.title}{row.original.has_file ? ' · Has slides' : ''}</div></div> },
    { accessorKey: 'applicant.name', header: 'Applicant', enableSorting: false, cell: ({ row }) => <div><strong>{row.original.applicant.name}</strong><div className="break-all text-xs text-text-muted">{row.original.applicant.email}</div></div> },
    {
      accessorKey: 'status',
      header: 'Status',
      enableSorting: false,
      cell: ({ row: { original: item } }) => (
        <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-1">
          <ProposalStatusBadge item={item} desktop />
          {item.has_checked_in ? <span className="badge badge-ink">Checked in</span> : null}
          {item.active_restriction?.status === 'active' ? <span className="badge badge-destructive">Restricted</span> : null}
        </div>
      ),
    },
    { accessorKey: 'submitted_at', header: 'Submitted', cell: ({ row }) => <span className="font-mono text-xs text-text-muted tabular-nums">{formatEventDateTime(row.original.submitted_at)}</span> },
    { id: 'actions', header: 'Actions', enableSorting: false, cell: ({ row }) => <div className="ui-flex ui-items-center ui-gap-2" onClick={(event) => event.stopPropagation()}><Button asChild size="sm" variant={canReview(row.original) ? 'primary' : 'outline'}><Link to={`/admin/submissions/${row.original.id}`}>{canReview(row.original) ? 'View and review' : 'View details'}</Link></Button></div> },
  ], [canReview]);

  const inspector = active ? <ApplicantInspectorPanel title={active.applicant.name} subtitle={active.applicant.email} fields={[{ label: 'Topic', value: `Submission: ${active.topic_title}` }, { label: 'Event', value: active.event.title }, { label: 'Tags', value: active.tags.length ? active.tags.join(', ') : 'No tags' }, { label: 'Submitted', value: formatEventDateTime(active.submitted_at), mono: true }, { label: 'Slide', value: active.has_file ? 'Attached' : 'Not attached' }]} actions={<><Button size="sm" onClick={() => navigate(`/admin/submissions/${active.id}`)}>Approve submission</Button><Button size="sm" variant="outline" onClick={() => navigate(`/admin/submissions/${active.id}`)}>Request changes</Button><Button size="sm" variant="destructive-outline" onClick={() => navigate(`/admin/submissions/${active.id}`)}>Reject</Button></>} detailHref={`/admin/submissions/${active.id}`} /> : null;

  const reviewSorting: SortingState = [{ id: 'submitted_at', desc: sort.startsWith('-') }];

  return (
    <div className="ui-flex ui-flex-col ui-gap-6">
      <header>
        <div className="ui-flex ui-flex-wrap ui-items-center ui-gap-2">
          <h1 ref={headingRef} tabIndex={-1} className="page-title scroll-mt-24 focus-visible:shadow-focus">
            Speaker review queue
          </h1>
          <LiveStatusBadge module="realtime.review_queue" showWhenPaused={false} />
        </div>
        <p className="page-subtitle">Review speaker proposals by event, view attached slides, and respond to applicants.</p>
      </header>
      <Card compact>
        <div className="grid grid-cols-1 gap-3 md:grid-cols-3">
          <label className="ui-flex ui-flex-col ui-gap-2">
            <span className="text-sm font-medium">Search by topic, tag, speaker, or event</span>
            <span className="relative">
              <Search className="absolute left-4 top-1/2 size-ext-16 -translate-y-1/2 text-text-muted" aria-hidden="true" />
              <input
                type="search"
                className="box-border min-h-control-lg ui-w-full rounded-md border border-solid border-border-default bg-surface-base py-2 pl-10 pr-4 font-sans text-base shadow-ring outline-hidden focus-visible:shadow-focus md:text-sm"
                placeholder="Topic, tag, speaker, or event"
                value={searchInput}
                onChange={(event) => setSearchInput(event.target.value)}
              />
            </span>
          </label>
          <label className="ui-flex ui-flex-col ui-gap-2">
            <span className="text-sm font-medium">Status</span>
            <NativeSelect
              className="min-h-control-lg"
              value={status}
              onChange={(event) => updateParam('status', event.target.value === 'can_review' ? '' : event.target.value)}
            >
              <option value="can_review">Can review</option>
              <option value="pending">Pending review</option>
              <option value="revision_requested">Changes requested</option>
              <option value="approved">Approved</option>
              <option value="rejected">Rejected</option>
              <option value="withdrawn">Withdrawn</option>
              <option value="revoked">Revoked</option>
              <option value="all">All statuses</option>
            </NativeSelect>
          </label>
          <label className="ui-flex ui-flex-col ui-gap-2">
            <span className="text-sm font-medium">Sort by</span>
            <NativeSelect className="min-h-control-lg" value={sort} onChange={(event) => updateParam('sort', event.target.value)}>
              <option value="submitted_at">Oldest submitted first</option>
              <option value="-submitted_at">Newest submitted first</option>
            </NativeSelect>
          </label>
        </div>
        {eventId ? (
          <div className="ui-mt-3 ui-flex ui-flex-wrap ui-items-start ui-gap-2 text-sm text-text-muted">
            <div className="min-w-0 wrap-anywhere">
              <span>Event filter</span>{' '}
              <strong>{eventTitle || 'Selected event'}</strong>
              {!eventTitle && (
                <details>
                  <summary className="cursor-pointer">Event filter details</summary>
                  <code className="font-mono">{eventId}</code>
                </details>
              )}
            </div>
            <Button size="sm" variant="outline" onClick={() => updateParam('event_id', '')}>Clear event filter</Button>
          </div>
        ) : null}
      </Card>
      {errorMsg ? (
        <Alert tone="destructive">{errorMsg}</Alert>
      ) : loading ? (
        <LoadingState label="Loading proposals..." />
      ) : !result || rows.length === 0 ? (
        <EmptyState
          title="No proposals in this queue"
          description={status === 'can_review' ? 'Check all proposal statuses within the current event and search filters.' : 'Try changing your filters or search term.'}
          action={status === 'can_review' ? (
            <Button size="sm" variant="outline" onClick={() => {
              updateParam('status', 'all');
              headingRef.current?.focus({ preventScroll: true });
            }}>
              Show all statuses
            </Button>
          ) : undefined}
        />
      ) : (
        <ApprovalSplitWorkbench
          hasSelection={Boolean(active)}
          inspector={inspector}
          inspectorOpen={drawerOpen}
          onInspectorOpenChange={setDrawerOpen}
          announcement={undefined}
          shortcuts={{
            approve: active && canReview(active) ? () => navigate(`/admin/submissions/${active.id}`) : undefined,
            reject: active ? () => navigate(`/admin/submissions/${active.id}`) : undefined,
            next: () => {
              const next = rows[Math.min(rows.length - 1, activeIndex + 1)];
              if (next) setActiveId(next.id);
            },
            previous: () => {
              const previous = rows[Math.max(0, activeIndex - 1)];
              if (previous) setActiveId(previous.id);
            },
          }}
          list={
            <DataTable
              ariaLabel="Speaker review queue"
              columns={columns}
              data={rows}
              getRowId={(row) => row.id}
              sorting={reviewSorting}
              onSortingChange={(next) => updateParam('sort', next[0]?.desc ? '-submitted_at' : 'submitted_at')}
              selectedId={active?.id}
              onRowOpen={(item) => {
                setActiveId(item.id);
                if (window.innerWidth < 1024) setDrawerOpen(true);
              }}
              meta={result.meta}
              topPaginationLabel="Top pagination"
              onPageChange={changePage}
              mobileCard={(item, selected) => (
                <article className={`ui-w-full rounded-md border border-solid bg-surface-base p-4 text-left shadow-card ${selected ? 'border-border-focus' : 'border-border-hairline'}`}>
                  <button
                    type="button"
                    className="ui-w-full border-0 bg-transparent p-0 text-left outline-hidden focus-visible:shadow-focus"
                    onClick={() => { setActiveId(item.id); setDrawerOpen(true); }}
                  >
                    <div className="ui-flex ui-items-start ui-justify-between ui-gap-3">
                      <div>
                        <strong>{item.topic_title}</strong>
                        <div className="ui-mt-2 text-sm text-text-muted">{item.applicant.name} · {item.event.title}</div>
                      </div>
                      <ChevronRight className="size-ext-16" aria-hidden="true" />
                    </div>
                    <div className="ui-mt-3"><ProposalStatusBadge item={item} /></div>
                  </button>
                  <div className="ui-mt-3">
                    <Button asChild size="lg" variant={canReview(item) ? 'primary' : 'outline'}>
                      <Link to={`/admin/submissions/${item.id}`}>{canReview(item) ? 'View and review' : 'View details'}</Link>
                    </Button>
                  </div>
                </article>
              )}
            />
          }
        />
      )}
    </div>
  );
}
