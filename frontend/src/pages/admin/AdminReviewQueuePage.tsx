import type { SortingState } from '@tanstack/react-table';
import type { LegacyColumnDef as ColumnDef } from '@tanstack/react-table/legacy';
import { ChevronRight, FileText, Search } from 'lucide-react';
import { useCallback, useEffect, useMemo, useState } from 'react';
import { Link, useNavigate, useSearchParams } from 'react-router-dom';
import { DataTable } from '../../components/admin/data-table/DataTable';
import { ApplicantInspectorPanel } from '../../components/admin/workbench/ApplicantInspectorPanel';
import { ApprovalSplitWorkbench } from '../../components/admin/workbench/ApprovalSplitWorkbench';
import { Alert } from '../../components/ui/Alert';
import { Button } from '../../components/ui/Button';
import { Card } from '../../components/ui/Card';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { NativeSelect } from '../../components/ui/NativeSelect';
import { StatusBadge } from '../../components/ui/status-badge';
import { apiFetch } from '../../lib/api';
import { getFriendlyErrorMessage } from '../../lib/errors';
import { computeEffectiveSubmissionStatus, formatEventDateTime, submissionStatusLabel } from '../../lib/format';
import { hasMinSearchTermLength } from '../../lib/search';
import type { AdminSpeakerSubmissionSummaryView, ListResponse } from '../../types/api';

export function AdminReviewQueuePage() {
  const navigate = useNavigate();
  const [searchParams, setSearchParams] = useSearchParams();
  const status = searchParams.get('status') || 'pending';
  const sort = searchParams.get('sort') || 'submitted_at';
  const eventId = searchParams.get('event_id') || '';
  const qParam = searchParams.get('q') || '';
  const page = Math.max(1, Number(searchParams.get('page') || '1') || 1);
  const [searchInput, setSearchInput] = useState(qParam);
  const [result, setResult] = useState<ListResponse<AdminSpeakerSubmissionSummaryView> | null>(null);
  const [loading, setLoading] = useState(true);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [activeId, setActiveId] = useState<string | null>(null);
  const [drawerOpen, setDrawerOpen] = useState(false);

  useEffect(() => {
    const timer = window.setTimeout(() => {
      const trimmed = searchInput.trim();
      if (trimmed === qParam) return;
      if (trimmed.length > 0 && !hasMinSearchTermLength(trimmed)) return;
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
      return apiFetch<ListResponse<AdminSpeakerSubmissionSummaryView>>('/api/v1/admin/speaker-submissions', { query: { event_id: eventId || undefined, status: status === 'all' ? undefined : status, q: hasMinSearchTermLength(qParam) ? qParam.trim() : undefined, sort, page, page_size: 20 }, signal: controller.signal });
    })
      .then((response) => { if (response && !controller.signal.aborted) setResult(response); })
      .catch((error) => { if (!(error instanceof DOMException && error.name === 'AbortError') && !controller.signal.aborted) setErrorMsg(getFriendlyErrorMessage(error)); })
      .finally(() => { if (!controller.signal.aborted) setLoading(false); });
    return () => controller.abort();
  }, [eventId, page, qParam, sort, status]);

  const updateParam = (key: string, value: string) => { const next = new URLSearchParams(searchParams); if (value) next.set(key, value); else next.delete(key); if (key !== 'page') next.set('page', '1'); setSearchParams(next); };
  const rows = result?.data ?? [];
  const active = rows.find((row) => row.id === activeId) ?? null;
  const activeIndex = active ? rows.findIndex((row) => row.id === active.id) : -1;
  const canReview = useCallback((item: AdminSpeakerSubmissionSummaryView) => (item.status === 'pending' || item.status === 'revision_requested') && item.event.status === 'published', []);
  const columns = useMemo<ColumnDef<AdminSpeakerSubmissionSummaryView>[]>(() => [
    { accessorKey: 'topic_title', header: 'Chủ đề', enableSorting: false, cell: ({ row }) => <div className="max-w-72 whitespace-normal"><strong>{row.original.topic_title}</strong><div className="ui-mt-2 text-xs text-text-muted">{row.original.event.title}</div></div> },
    { accessorKey: 'applicant.name', header: 'Ứng viên', enableSorting: false, cell: ({ row }) => <div><strong>{row.original.applicant.name}</strong><div className="break-all text-xs text-text-muted">{row.original.applicant.email}</div></div> },
    { accessorKey: 'status', header: 'Trạng thái', enableSorting: false, cell: ({ row }) => { const effective = computeEffectiveSubmissionStatus(row.original.status, row.original.event.status, row.original.effective_status); return <StatusBadge status={row.original.status} effectiveStatus={row.original.effective_status} state={effective.includes('cancel') ? 'canceled' : effective.includes('completed') || effective.includes('expired') ? 'past' : undefined} className={effective.includes('cancel') ? 'badge badge-destructive' : effective.includes('completed') || effective.includes('expired') ? 'badge badge-outline' : 'badge badge-neutral'} label={submissionStatusLabel(effective)} />; } },
    { accessorKey: 'has_file', header: 'Slide', enableSorting: false, cell: ({ row }) => row.original.has_file ? <span className="ui-flex ui-items-center ui-gap-2"><FileText className="size-ext-16" aria-hidden="true" /> Có slide</span> : <span className="text-text-muted">Chưa có</span> },
    { accessorKey: 'submitted_at', header: 'Thời gian nộp', cell: ({ row }) => <span className="font-mono text-xs text-text-muted tabular-nums">{formatEventDateTime(row.original.submitted_at)}</span> },
    { id: 'actions', header: 'Thao tác', enableSorting: false, cell: ({ row }) => <div className="ui-flex ui-items-center ui-gap-2" onClick={(event) => event.stopPropagation()}><Button asChild size="sm" variant={canReview(row.original) ? 'primary' : 'outline'}><Link to={`/admin/submissions/${row.original.id}`}>{canReview(row.original) ? 'Xem & Xét duyệt' : 'Xem chi tiết'}</Link></Button></div> },
  ], [canReview]);

  const inspector = active ? <ApplicantInspectorPanel title={active.applicant.name} subtitle={active.applicant.email} fields={[{ label: 'Chủ đề', value: `Bài nộp: ${active.topic_title}` }, { label: 'Sự kiện', value: active.event.title }, { label: 'Thẻ', value: active.tags.length ? active.tags.join(', ') : 'Không có thẻ' }, { label: 'Ngày nộp', value: formatEventDateTime(active.submitted_at), mono: true }, { label: 'Slide', value: active.has_file ? 'Đã đính kèm' : 'Chưa đính kèm' }]} actions={<><Button size="sm" onClick={() => navigate(`/admin/submissions/${active.id}`)}>Duyệt bài nộp</Button><Button size="sm" variant="outline" onClick={() => navigate(`/admin/submissions/${active.id}`)}>Yêu cầu chỉnh sửa</Button><Button size="sm" variant="destructive-outline" onClick={() => navigate(`/admin/submissions/${active.id}`)}>Từ chối</Button></>} detailHref={`/admin/submissions/${active.id}`} /> : null;

  const reviewSorting: SortingState = [{ id: 'submitted_at', desc: sort.startsWith('-') }];

  return <div className="ui-flex ui-flex-col ui-gap-6"><header><h1 className="page-title">Hàng chờ duyệt diễn giả</h1><p className="page-subtitle">Xét duyệt các đề xuất diễn giả theo từng sự kiện, xem slide đính kèm và phản hồi ứng viên.</p></header><Card compact><div className="grid grid-cols-1 gap-3 md:grid-cols-3"><label className="ui-flex ui-flex-col ui-gap-2"><span className="text-sm font-medium">Tìm theo chủ đề, thẻ, diễn giả hoặc sự kiện</span><span className="relative"><Search className="absolute left-4 top-1/2 size-ext-16 -translate-y-1/2 text-text-muted" aria-hidden="true" /><input type="search" className="box-border min-h-control-lg ui-w-full rounded-md border border-solid border-border-default bg-surface-base py-2 pl-10 pr-4 font-sans text-sm shadow-ring outline-hidden focus-visible:shadow-focus" placeholder="Chủ đề, thẻ, diễn giả hoặc sự kiện" value={searchInput} onChange={(event) => setSearchInput(event.target.value)} /></span></label><label className="ui-flex ui-flex-col ui-gap-2"><span className="text-sm font-medium">Trạng thái</span><NativeSelect className="min-h-control-lg" value={status} onChange={(event) => updateParam('status', event.target.value)}><option value="pending">Chờ duyệt</option><option value="revision_requested">Cần chỉnh sửa</option><option value="approved">Đã duyệt</option><option value="rejected">Bị từ chối</option><option value="withdrawn">Đã rút</option><option value="revoked">Đã thu hồi</option><option value="all">Tất cả trạng thái</option></NativeSelect></label><label className="ui-flex ui-flex-col ui-gap-2"><span className="text-sm font-medium">Sắp xếp</span><NativeSelect className="min-h-control-lg" value={sort} onChange={(event) => updateParam('sort', event.target.value)}><option value="submitted_at">Nộp sớm nhất trước</option><option value="-submitted_at">Mới nộp nhất trước</option></NativeSelect></label></div>{eventId ? <div className="ui-mt-3 text-sm text-text-muted">Đang lọc theo sự kiện <code className="font-mono">{eventId}</code>. <Button size="sm" variant="outline" onClick={() => updateParam('event_id', '')}>Xóa lọc sự kiện</Button></div> : null}</Card>{errorMsg ? <Alert tone="destructive">{errorMsg}</Alert> : null}{loading && !result ? <LoadingState label="Đang tải danh sách đề xuất..." /> : !result || rows.length === 0 ? <EmptyState title="Không có đề xuất nào trong hàng chờ này" description="Thử thay đổi từ khóa tìm kiếm hoặc chuyển bộ lọc sang Tất cả trạng thái." /> : <ApprovalSplitWorkbench hasSelection={Boolean(active)} inspector={inspector} inspectorOpen={drawerOpen} onInspectorOpenChange={setDrawerOpen} announcement={undefined} shortcuts={{ approve: active && canReview(active) ? () => navigate(`/admin/submissions/${active.id}`) : undefined, reject: active ? () => navigate(`/admin/submissions/${active.id}`) : undefined, next: () => { const next = rows[Math.min(rows.length - 1, activeIndex + 1)]; if (next) setActiveId(next.id); }, previous: () => { const previous = rows[Math.max(0, activeIndex - 1)]; if (previous) setActiveId(previous.id); } }} list={<DataTable ariaLabel="Hàng chờ duyệt diễn giả" columns={columns} data={rows} getRowId={(row) => row.id} sorting={reviewSorting} onSortingChange={(next) => updateParam('sort', next[0]?.desc ? '-submitted_at' : 'submitted_at')} selectedId={active?.id} onRowOpen={(item) => { setActiveId(item.id); if (window.innerWidth < 1024) setDrawerOpen(true); }} meta={result.meta} onPageChange={(nextPage) => updateParam('page', String(nextPage))} mobileCard={(item, selected) => <article className={`ui-w-full rounded-md border border-solid bg-surface-base p-4 text-left shadow-card ${selected ? 'border-border-focus' : 'border-border-hairline'}`}><button type="button" className="ui-w-full border-0 bg-transparent p-0 text-left outline-hidden focus-visible:shadow-focus" onClick={() => { setActiveId(item.id); setDrawerOpen(true); }}><div className="ui-flex ui-items-start ui-justify-between ui-gap-3"><div><strong>{item.topic_title}</strong><div className="ui-mt-2 text-sm text-text-muted">{item.applicant.name} · {item.event.title}</div></div><ChevronRight className="size-ext-16" aria-hidden="true" /></div><div className="ui-mt-3"><StatusBadge status={item.status} effectiveStatus={item.effective_status} /></div></button><div className="ui-mt-3"><Button asChild size="lg" variant={canReview(item) ? 'primary' : 'outline'}><Link to={`/admin/submissions/${item.id}`}>{canReview(item) ? 'Xem & Xét duyệt' : 'Xem chi tiết'}</Link></Button></div></article>} />} />}</div>;
}
