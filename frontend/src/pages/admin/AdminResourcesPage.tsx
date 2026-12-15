import { useCallback, useEffect, useRef, useState, type FormEvent } from 'react';
import {
  Archive,
  BookOpen,
  CheckCircle2,
  ExternalLink,
  Flag,
  Pencil,
  Plus,
  RotateCcw,
  Star,
  XCircle,
} from 'lucide-react';
import { Link } from 'react-router-dom';
import {
  AdminFilterBar,
  AdminFilterField,
  AdminPage,
  AdminPageHeader,
} from '@/components/admin/AdminPage';
import { AdminResourceEditorDialog } from '@/components/resources/AdminResourceEditorDialog';
import { Alert } from '@/components/ui/Alert';
import { Button } from '@/components/ui/Button';
import { Badge, Card } from '@/components/ui/Card';
import { EmptyState, LoadingState } from '@/components/ui/Feedback';
import { TextareaField, TextInput } from '@/components/ui/FormFields';
import { Input } from '@/components/ui/Input';
import { Modal } from '@/components/ui/Modal';
import { NativeSelect } from '@/components/ui/NativeSelect';
import { PaginatedList } from '@/components/ui/PaginatedList';
import { StatusPill } from '@/components/ui/StatusPill';
import { useAuth } from '@/context/AuthContext';
import { useEventStream } from '@/hooks/useEventStream';
import { getFriendlyErrorMessage } from '@/lib/errors';
import { formatEventDateTime } from '@/lib/format';
import {
  listAdminResourceReports,
  listAdminResources,
  resolveAdminResourceReport,
  updateAdminResource,
} from '@/lib/resourcesApi';
import type { StatusTone } from '@/lib/statusTone';
import { useDocumentTitle } from '@/lib/useDocumentTitle';
import { toSafeHttpsHref, validateOptionalHttpsUrl } from '@/lib/validation';
import type {
  AdminCuratedResourceView,
  AdminResourceReportView,
  ListResponse,
  ResourceHealthStatus,
  ResourceReportStatus,
  ResourceStatus,
} from '@/types/api';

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

function reportTone(status: ResourceReportStatus): StatusTone {
  switch (status) {
    case 'open':
      return 'warning';
    case 'resolved':
      return 'success';
    case 'dismissed':
      return 'neutral';
  }
}

export function AdminResourcesPage() {
  useDocumentTitle('Resource library management');
  const { isAdmin } = useAuth();

  const [activeTab, setActiveTab] = useState<'curated' | 'reports'>('curated');
  const [notice, setNotice] = useState<string | null>(null);

  // Curated Resources state
  const [curatedPage, setCuratedPage] = useState<ListResponse<AdminCuratedResourceView> | null>(null);
  const [curatedLoading, setCuratedLoading] = useState(true);
  const [curatedError, setCuratedError] = useState<string | null>(null);
  const [statusFilter, setStatusFilter] = useState<'all' | ResourceStatus>('all');
  const [healthFilter, setHealthFilter] = useState<'all' | ResourceHealthStatus>('all');
  const [queryDraft, setQueryDraft] = useState('');
  const [appliedQuery, setAppliedQuery] = useState('');
  const [pageNum, setPageNum] = useState(1);
  const [editorOpen, setEditorOpen] = useState(false);
  const [editingResource, setEditingResource] = useState<AdminCuratedResourceView | null>(null);
  const [busyResourceId, setBusyResourceId] = useState<string | null>(null);

  // Broken-link Reports state (Admin only)
  const [reportsPage, setReportsPage] = useState<ListResponse<AdminResourceReportView> | null>(null);
  const [reportsLoading, setReportsLoading] = useState(false);
  const [reportsError, setReportsError] = useState<string | null>(null);
  const [reportStatusFilter, setReportStatusFilter] = useState<'all' | ResourceReportStatus>('open');
  const [reportPageNum, setReportPageNum] = useState(1);

  const [triageTarget, setTriageTarget] = useState<AdminResourceReportView | null>(null);
  const [triageOutcome, setTriageOutcome] = useState<'resolved' | 'dismissed'>('resolved');
  const [triageNote, setTriageNote] = useState('');
  const [triageHealth, setTriageHealth] = useState<'' | ResourceHealthStatus>('');
  const [triageUrl, setTriageUrl] = useState('');
  const [triageBusy, setTriageBusy] = useState(false);
  const [triageError, setTriageError] = useState<string | null>(null);

  const curatedLoadedRef = useRef(false);
  const reportsLoadedRef = useRef(false);

  const loadCurated = useCallback(
    async (signal?: AbortSignal, silent = false) => {
      const skipSpinner = silent && curatedLoadedRef.current;
      if (!skipSpinner) {
        setCuratedLoading(true);
        setCuratedError(null);
      }
      try {
        const res = await listAdminResources(
          {
            status: statusFilter,
            health_status: healthFilter,
            q: appliedQuery || undefined,
            page: pageNum,
            page_size: 20,
          },
          signal,
        );
        if (!signal?.aborted) {
          setCuratedPage(res);
          setCuratedError(null);
          curatedLoadedRef.current = true;
        }
      } catch (err) {
        if (!signal?.aborted && !skipSpinner) setCuratedError(getFriendlyErrorMessage(err));
      } finally {
        if (!signal?.aborted && !skipSpinner) setCuratedLoading(false);
      }
    },
    [appliedQuery, healthFilter, pageNum, statusFilter],
  );

  const loadReports = useCallback(
    async (signal?: AbortSignal, silent = false) => {
      if (!isAdmin) return;
      const skipSpinner = silent && reportsLoadedRef.current;
      if (!skipSpinner) {
        setReportsLoading(true);
        setReportsError(null);
      }
      try {
        const res = await listAdminResourceReports(
          {
            status: reportStatusFilter,
            page: reportPageNum,
            page_size: 20,
          },
          signal,
        );
        if (!signal?.aborted) {
          setReportsPage(res);
          setReportsError(null);
          reportsLoadedRef.current = true;
        }
      } catch (err) {
        if (!signal?.aborted && !skipSpinner) setReportsError(getFriendlyErrorMessage(err));
      } finally {
        if (!signal?.aborted && !skipSpinner) setReportsLoading(false);
      }
    },
    [isAdmin, reportPageNum, reportStatusFilter],
  );

  useEventStream({
    module: 'realtime.event_resources',
    topics: ['public:resources'],
    onEvent: () => {
      void loadCurated(undefined, true);
      if (isAdmin && activeTab === 'reports') {
        void loadReports(undefined, true);
      }
    },
    onResync: () => {
      void loadCurated(undefined, true);
      if (isAdmin && activeTab === 'reports') {
        void loadReports(undefined, true);
      }
    },
  });

  useEffect(() => {
    const controller = new AbortController();
    void Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadCurated(controller.signal);
      }
    });
    return () => controller.abort();
  }, [loadCurated]);

  useEffect(() => {
    if (!isAdmin || activeTab !== 'reports') return;
    const controller = new AbortController();
    void Promise.resolve().then(() => {
      if (!controller.signal.aborted) {
        void loadReports(controller.signal);
      }
    });
    return () => controller.abort();
  }, [activeTab, isAdmin, loadReports]);

  const handleSavedResource = (item: AdminCuratedResourceView, created: boolean) => {
    setNotice(created ? `Added "${item.title}" to Resource Library.` : `Updated "${item.title}".`);
    setCuratedPage((prev) => {
      if (!prev) return prev;
      return {
        ...prev,
        data: created
          ? [item, ...prev.data]
          : prev.data.map((r) => (r.id === item.id ? item : r)),
      };
    });
  };

  const handleQuickPatch = async (
    item: AdminCuratedResourceView,
    patch: { is_featured?: boolean; status?: ResourceStatus },
    msg: string,
  ) => {
    setBusyResourceId(item.id);
    setCuratedError(null);
    try {
      const updated = await updateAdminResource(item.id, patch);
      setNotice(msg);
      setCuratedPage((prev) =>
        prev
          ? { ...prev, data: prev.data.map((r) => (r.id === updated.id ? updated : r)) }
          : prev,
      );
    } catch (err) {
      setCuratedError(getFriendlyErrorMessage(err));
    } finally {
      setBusyResourceId(null);
    }
  };

  const openTriageModal = (report: AdminResourceReportView, outcome: 'resolved' | 'dismissed') => {
    setTriageTarget(report);
    setTriageOutcome(outcome);
    setTriageNote('');
    setTriageHealth(
      report.source_kind === 'community_resource'
        ? outcome === 'resolved'
          ? 'healthy'
          : ''
        : '',
    );
    setTriageUrl(
      report.source_kind === 'community_resource' && outcome === 'resolved'
        ? (report.target_url ?? '')
        : '',
    );
    setTriageError(null);
  };

  const handleResolveSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!triageTarget || triageBusy) return;
    setTriageError(null);

    const isCurated = triageTarget.source_kind === 'community_resource';
    const trimmedUrl = triageUrl.trim();
    if (isCurated && trimmedUrl && trimmedUrl !== (triageTarget.target_url ?? '')) {
      const urlErr = validateOptionalHttpsUrl(trimmedUrl, 'Updated URL', 1024);
      if (urlErr) {
        setTriageError(urlErr);
        return;
      }
    }

    setTriageBusy(true);
    try {
      const updated = await resolveAdminResourceReport(triageTarget.id, {
        status: triageOutcome,
        resolution_note: triageNote.trim() || undefined,
        health_status: isCurated && triageHealth ? triageHealth : undefined,
        updated_url:
          isCurated && trimmedUrl && trimmedUrl !== (triageTarget.target_url ?? '')
            ? trimmedUrl
            : undefined,
      });
      setNotice(`Report ${triageOutcome} cleanly.`);
      setReportsPage((prev) =>
        prev
          ? { ...prev, data: prev.data.map((r) => (r.id === updated.id ? updated : r)) }
          : prev,
      );
      setTriageTarget(null);
      void loadCurated();
    } catch (err) {
      setTriageError(getFriendlyErrorMessage(err));
    } finally {
      setTriageBusy(false);
    }
  };

  return (
    <AdminPage>
      <AdminPageHeader
        title="Community Resource Library"
        description={
          isAdmin
            ? 'Curate supplemental AWS guides, manage featured picks, and resolve member broken-link reports.'
            : 'Manage curated workshop guides and external links for your assigned events.'
        }
        actions={
          <div className="ui-flex flex-wrap gap-2">
            <Button asChild variant="outline" size="sm">
              <Link to="/resources">View public library</Link>
            </Button>
            <Button
              type="button"
              size="sm"
              onClick={() => {
                setEditingResource(null);
                setEditorOpen(true);
              }}
            >
              <Plus size={14} aria-hidden="true" />
              Add resource
            </Button>
          </div>
        }
      />

      {notice ? <Alert tone="success">{notice}</Alert> : null}

      {isAdmin ? (
        <div role="tablist" aria-label="Resource management views" className="ui-flex flex-wrap gap-2">
          <Button
            type="button"
            role="tab"
            aria-selected={activeTab === 'curated'}
            variant={activeTab === 'curated' ? 'primary' : 'outline'}
            size="sm"
            onClick={() => setActiveTab('curated')}
          >
            <BookOpen size={14} aria-hidden="true" />
            Curated resources
          </Button>
          <Button
            type="button"
            role="tab"
            aria-selected={activeTab === 'reports'}
            variant={activeTab === 'reports' ? 'primary' : 'outline'}
            size="sm"
            onClick={() => setActiveTab('reports')}
          >
            <Flag size={14} aria-hidden="true" />
            Broken-link reports
          </Button>
        </div>
      ) : null}

      {activeTab === 'curated' ? (
        <div className="ui-flex flex-col gap-4">
          <form
            onSubmit={(e) => {
              e.preventDefault();
              setAppliedQuery(queryDraft.trim());
              setPageNum(1);
            }}
          >
            <AdminFilterBar>
            <AdminFilterField label="Search" htmlFor="admin-resources-q">
              <Input
                id="admin-resources-q"
                type="search"
                value={queryDraft}
                placeholder="Title, description, tag..."
                onChange={(e) => setQueryDraft(e.target.value)}
              />
            </AdminFilterField>
            <AdminFilterField label="Status" htmlFor="admin-resources-status">
              <NativeSelect
                id="admin-resources-status"
                value={statusFilter}
                onChange={(e) => {
                  setStatusFilter(e.target.value as 'all' | ResourceStatus);
                  setPageNum(1);
                }}
              >
                <option value="all">All statuses</option>
                <option value="published">Published</option>
                <option value="archived">Archived</option>
              </NativeSelect>
            </AdminFilterField>
            <AdminFilterField label="Health" htmlFor="admin-resources-health">
              <NativeSelect
                id="admin-resources-health"
                value={healthFilter}
                onChange={(e) => {
                  setHealthFilter(e.target.value as 'all' | ResourceHealthStatus);
                  setPageNum(1);
                }}
              >
                <option value="all">All health states</option>
                <option value="needs_review">Needs review</option>
                <option value="outdated">Outdated</option>
                <option value="broken">Broken</option>
                <option value="healthy">Healthy</option>
              </NativeSelect>
            </AdminFilterField>
            <div className="ui-flex items-end">
              <Button type="submit" size="sm" variant="outline">
                Apply
              </Button>
            </div>
            </AdminFilterBar>
          </form>

          {curatedError ? <Alert tone="destructive">{curatedError}</Alert> : null}

          {curatedLoading && !curatedPage ? (
            <LoadingState label="Loading curated resources..." />
          ) : (curatedPage?.data.length ?? 0) === 0 ? (
            <EmptyState
              title="No curated resources match these filters"
              description="Create a guide or external link to feature high-value AWS resources."
            />
          ) : (
            <PaginatedList meta={curatedPage?.meta} onPageChange={setPageNum}>
              <div className="ui-flex flex-col gap-3">
                {(curatedPage?.data ?? []).map((item) => {
                  const safeHref = toSafeHttpsHref(item.url, 1024);
                  const isBusy = busyResourceId === item.id;
                  return (
                    <Card key={item.id} compact className="ui-flex flex-wrap items-start justify-between gap-4">
                      <div className="min-w-0 flex-1">
                        <div className="ui-flex flex-wrap items-center gap-2">
                          <h2 className="ui-m-0 text-base font-semibold text-text-strong">{item.title}</h2>
                          <Badge tone="neutral">{item.resource_kind}</Badge>
                          {item.is_featured ? <Badge tone="ink">Featured</Badge> : null}
                        <StatusPill tone={healthTone(item.health_status)}>{item.health_status}</StatusPill>
                        {item.status === 'archived' ? <Badge tone="outline">Archived</Badge> : null}
                      </div>
                      {item.description ? (
                        <p className="ui-m-0 mt-1 text-sm text-text-muted">{item.description}</p>
                      ) : null}
                      <div className="ui-flex mt-2 flex-wrap items-center gap-3 text-xs text-text-subtle">
                        {safeHref ? (
                          <a
                            href={safeHref}
                            target="_blank"
                            rel="noopener noreferrer"
                            className="inline-flex items-center gap-1 underline underline-offset-4 hover:text-text-strong"
                          >
                            {safeHref}
                            <ExternalLink size={12} aria-hidden="true" />
                          </a>
                        ) : null}
                        {item.event ? <span>Event: {item.event.title}</span> : <span>Global resource</span>}
                        <span className="tabular-nums">{item.access_count} views</span>
                      </div>
                    </div>

                    <div className="ui-flex flex-wrap items-center gap-2">
                      <Button
                        type="button"
                        size="sm"
                        variant="outline"
                        disabled={isBusy}
                        onClick={() =>
                          void handleQuickPatch(
                            item,
                            { is_featured: !item.is_featured },
                            item.is_featured ? 'Removed featured pin.' : 'Pinned as featured.',
                          )
                        }
                      >
                        <Star size={13} aria-hidden="true" />
                        {item.is_featured ? 'Unfeature' : 'Feature'}
                      </Button>
                      <Button
                        type="button"
                        size="sm"
                        variant="outline"
                        disabled={isBusy}
                        onClick={() => {
                          setEditingResource(item);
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
                        onClick={() =>
                          void handleQuickPatch(
                            item,
                            { status: item.status === 'published' ? 'archived' : 'published' },
                            item.status === 'published' ? 'Resource archived.' : 'Resource restored.',
                          )
                        }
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
                  </Card>
                );
              })}
              </div>
            </PaginatedList>
          )}
        </div>
      ) : (
        <div className="ui-flex flex-col gap-4">
          <AdminFilterBar>
            <AdminFilterField label="Report status" htmlFor="admin-reports-status">
              <NativeSelect
                id="admin-reports-status"
                value={reportStatusFilter}
                onChange={(e) => {
                  setReportStatusFilter(e.target.value as 'all' | ResourceReportStatus);
                  setReportPageNum(1);
                }}
              >
                <option value="open">Open queue</option>
                <option value="resolved">Resolved</option>
                <option value="dismissed">Dismissed</option>
                <option value="all">All reports</option>
              </NativeSelect>
            </AdminFilterField>
          </AdminFilterBar>

          {reportsError ? <Alert tone="destructive">{reportsError}</Alert> : null}

          {reportsLoading && !reportsPage ? (
            <LoadingState label="Loading resource reports..." />
          ) : (reportsPage?.data.length ?? 0) === 0 ? (
            <EmptyState
              title="No resource reports in this queue"
              description="Member broken-link and outdated content flags appear here for review."
            />
          ) : (
            <PaginatedList meta={reportsPage?.meta} onPageChange={setReportPageNum}>
              <div className="ui-flex flex-col gap-3">
                {(reportsPage?.data ?? []).map((report) => (
                <Card key={report.id} compact className="ui-flex flex-wrap items-start justify-between gap-4">
                  <div className="min-w-0 flex-1">
                    <div className="ui-flex flex-wrap items-center gap-2">
                      <span className="font-semibold text-text-strong">
                        {report.target_title ?? report.target_pid}
                      </span>
                      <Badge tone="neutral">{report.source_kind}</Badge>
                      <Badge tone="outline">{report.reason}</Badge>
                      <StatusPill tone={reportTone(report.status)}>{report.status}</StatusPill>
                    </div>
                    {report.details ? (
                      <p className="ui-m-0 mt-1.5 text-sm text-text-default">{report.details}</p>
                    ) : null}
                    <div className="ui-flex mt-2 flex-wrap items-center gap-3 text-xs text-text-subtle">
                      <span>Reported by {report.reporter_name}</span>
                      <span>· {formatEventDateTime(report.created_at)}</span>
                      {report.resolution_note ? (
                        <span>· Note: {report.resolution_note}</span>
                      ) : null}
                    </div>
                  </div>

                  {report.status === 'open' ? (
                    <div className="ui-flex flex-wrap items-center gap-2">
                      <Button
                        type="button"
                        size="sm"
                        variant="primary"
                        onClick={() => openTriageModal(report, 'resolved')}
                      >
                        <CheckCircle2 size={13} aria-hidden="true" />
                        Resolve
                      </Button>
                      <Button
                        type="button"
                        size="sm"
                        variant="outline"
                        onClick={() => openTriageModal(report, 'dismissed')}
                      >
                        <XCircle size={13} aria-hidden="true" />
                        Dismiss
                      </Button>
                    </div>
                  ) : null}
                </Card>
                ))}
              </div>
            </PaginatedList>
          )}
        </div>
      )}

      <AdminResourceEditorDialog
        open={editorOpen}
        editing={editingResource}
        isGlobalAdmin={isAdmin}
        onClose={() => setEditorOpen(false)}
        onSaved={handleSavedResource}
      />

      <Modal
        open={Boolean(triageTarget)}
        title={triageOutcome === 'resolved' ? 'Resolve resource report' : 'Dismiss resource report'}
        size="sm"
        onClose={() => {
          if (!triageBusy) setTriageTarget(null);
        }}
      >
        {triageTarget ? (
          <form className="ui-flex flex-col gap-4" onSubmit={(e) => void handleResolveSubmit(e)}>
            {triageError ? <Alert tone="destructive">{triageError}</Alert> : null}

            <p className="ui-m-0 text-sm text-text-muted">
              Target: <strong className="text-text-strong">{triageTarget.target_title ?? triageTarget.target_pid}</strong>
            </p>

            {triageTarget.source_kind === 'community_resource' ? (
              <>
                {triageOutcome === 'resolved' ? (
                  <TextInput
                    id="triage-updated-url"
                    type="url"
                    label="Updated HTTPS URL (optional)"
                    maxLength={1024}
                    disabled={triageBusy}
                    value={triageUrl}
                    onChange={(e) => setTriageUrl(e.target.value)}
                  />
                ) : null}
                <div className="ui-flex flex-col gap-1">
                  <label htmlFor="triage-health-status" className="text-sm font-medium text-text-strong">
                    Update resource health
                  </label>
                  <NativeSelect
                    id="triage-health-status"
                    value={triageHealth}
                    disabled={triageBusy}
                    onChange={(e) => setTriageHealth(e.target.value as '' | ResourceHealthStatus)}
                  >
                    <option value="">Keep automatic transition</option>
                    <option value="healthy">Healthy</option>
                    <option value="outdated">Outdated</option>
                    <option value="broken">Broken (hide publicly)</option>
                  </NativeSelect>
                </div>
              </>
            ) : null}

            <TextareaField
              id="triage-resolution-note"
              label="Resolution note (optional)"
              rows={3}
              maxLength={500}
              disabled={triageBusy}
              placeholder="Explain what was updated or verified..."
              value={triageNote}
              onChange={(e) => setTriageNote(e.target.value)}
            />

            <div className="ui-flex justify-end gap-2">
              <Button type="button" variant="secondary" disabled={triageBusy} onClick={() => setTriageTarget(null)}>
                Cancel
              </Button>
              <Button type="submit" variant="primary" loading={triageBusy} disabled={triageBusy}>
                Confirm {triageOutcome}
              </Button>
            </div>
          </form>
        ) : null}
      </Modal>
    </AdminPage>
  );
}
