import type { LegacyColumnDef as ColumnDef } from '@tanstack/react-table/legacy';
import type { RowSelectionState, SortingState } from '@tanstack/react-table';
import { ChevronRight, PlusCircle } from 'lucide-react';
import { useCallback, useMemo, useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { ApplicantAttendanceBadge } from '../../../components/admin/ApplicantAttendanceBadge';
import { DataTable } from '../../../components/admin/data-table/DataTable';
import { ApplicantInspectorPanel } from '../../../components/admin/workbench/ApplicantInspectorPanel';
import { ApprovalSplitWorkbench } from '../../../components/admin/workbench/ApprovalSplitWorkbench';
import { BulkActionBar } from '../../../components/admin/workbench/BulkActionBar';
import { Alert } from '../../../components/ui/Alert';
import { Button } from '../../../components/ui/Button';
import { EmptyState, LoadingState } from '../../../components/ui/Feedback';
import { StatusBadge } from '../../../components/ui/status-badge';
import { approveBlockedReasonLabel, formatEventDateTime, formatPendingAge, promotionModeLabel, queueCategoryLabel } from '../../../lib/format';
import type { AdminRegistrationView } from '../../../types/api';
import type { AdminRegistrationsQueueModel } from './useAdminRegistrationsQueue';

export function QueueTable({ model }: { model: AdminRegistrationsQueueModel }) {
  const navigate = useNavigate();
  const { status, sort, result, loading, loadError, approvingId, load, updateParam, openPriorityOverrideModal, handleQuickApprove, openGrantExtraModal } = model;
  const [activeId, setActiveId] = useState<string | null>(null);
  const [drawerOpen, setDrawerOpen] = useState(false);
  const [selection, setSelection] = useState<RowSelectionState>({});
  const rows = result?.data ?? [];
  const active = rows.find((item) => item.id === activeId) ?? null;
  const activeIndex = active ? rows.findIndex((item) => item.id === active.id) : -1;

  const openRow = (item: AdminRegistrationView) => { setActiveId(item.id); if (window.innerWidth < 1024) setDrawerOpen(true); };
  const actionFor = useCallback((item: AdminRegistrationView) => {
    if (item.review.can_approve) return () => void handleQuickApprove(item);
    if (item.review.can_approve_with_priority_override) return () => openPriorityOverrideModal(item);
    return undefined;
  }, [handleQuickApprove, openPriorityOverrideModal]);

  const columns = useMemo<ColumnDef<AdminRegistrationView>[]>(() => [
    { accessorKey: 'applicant.name', header: 'Ứng viên', enableSorting: false, cell: ({ row }) => <div className="max-w-64 whitespace-normal"><strong className="text-text-strong">{row.original.applicant.name}</strong><div className="break-all text-xs text-text-muted">{row.original.applicant.email}</div><div className="ui-mt-2"><ApplicantAttendanceBadge applicantId={row.original.applicant.id} attendance={row.original.applicant_attendance} /></div></div> },
    { accessorKey: 'event.title', header: 'Sự kiện', enableSorting: false, cell: ({ row }) => <div className="max-w-64 whitespace-normal"><strong>{row.original.event.title}</strong><div className="ui-mt-2 font-mono text-xs text-text-muted tabular-nums">{row.original.event.registered_count}/{row.original.event.capacity} đã duyệt · còn {row.original.event.seats_remaining} chỗ</div></div> },
    { accessorKey: 'priority_rank', header: 'Ưu tiên', cell: ({ row }) => <div className="whitespace-normal"><span className="font-mono text-sm tabular-nums">{typeof row.original.priority_rank === 'number' ? `Hạng #${row.original.priority_rank}` : '—'}</span><div className="ui-mt-2 text-xs text-text-muted">{queueCategoryLabel(row.original.queue_category ?? 'direct_pending')}{row.original.queue_category === 'promoted_waitlist' && row.original.application?.original_waitlist_position ? ` (#${row.original.application.original_waitlist_position})` : ''}</div>{row.original.application?.promotion_mode ? <div className="ui-mt-2 text-xs text-text-muted">{promotionModeLabel(row.original.application.promotion_mode)}</div> : null}{row.original.is_stalled ? <div className="ui-mt-2 text-xs font-medium text-status-error-text">Quá hạn xét duyệt</div> : null}{!row.original.review.can_approve && approveBlockedReasonLabel(row.original.review.approve_blocked_reason) ? <div className="ui-mt-2 max-w-64 text-xs text-text-muted">{approveBlockedReasonLabel(row.original.review.approve_blocked_reason)}</div> : null}</div> },
    { accessorKey: 'applied_at', header: 'Ngày nộp', cell: ({ row }) => <div className="font-mono text-xs text-text-muted tabular-nums">{formatEventDateTime(row.original.applied_at)}{row.original.pending_age_seconds != null ? <div>{formatPendingAge(row.original.pending_age_seconds)}</div> : null}</div> },
    { accessorKey: 'status', header: 'Trạng thái', enableSorting: false, cell: ({ row }) => <StatusBadge status={row.original.status} effectiveStatus={row.original.effective_status} /> },
    { id: 'actions', header: 'Thao tác', enableSorting: false, cell: ({ row }) => <div className="ui-flex ui-items-center ui-gap-2" onClick={(event) => event.stopPropagation()}>{row.original.status === 'pending' && row.original.event.status === 'published' ? <Button size="sm" aria-label={row.original.review.can_approve ? 'Duyệt nhanh' : row.original.review.can_approve_with_priority_override ? 'Duyệt vượt thứ tự' : 'Duyệt nhanh'} disabled={!actionFor(row.original) || approvingId !== null} loading={approvingId === row.original.id} onClick={actionFor(row.original)}>{row.original.review.can_approve ? 'Duyệt' : row.original.review.can_approve_with_priority_override ? 'Duyệt vượt thứ tự' : 'Duyệt'}</Button> : null}<Button size="sm" variant="secondary" disabled={row.original.status !== 'pending' || row.original.applicant.status !== 'active' || model.user?.id === row.original.applicant.id || row.original.extra_slot?.effective_status === 'allocated'} onClick={() => openGrantExtraModal(row.original)}><PlusCircle className="size-ext-16" aria-hidden="true" /> Cấp suất bổ sung</Button><Button size="sm" variant="outline" onClick={() => navigate(`/admin/registrations/${row.original.id}`)}>Xử lý</Button></div> },
  ], [actionFor, approvingId, model.user?.id, navigate, openGrantExtraModal]);

  const inspector = active ? <ApplicantInspectorPanel
    title={active.applicant.name}
    subtitle={active.applicant.email}
    warning={approveBlockedReasonLabel(active.review.approve_blocked_reason) ?? undefined}
    fields={[
      { label: 'Sự kiện', value: active.event.title },
      { label: 'Nguồn hồ sơ', value: queueCategoryLabel(active.queue_category ?? 'direct_pending') },
      { label: 'Lý do tham gia', value: active.application?.reason?.trim() || 'Đăng ký trực tiếp (phiên bản trước)' },
      { label: 'Ngày nộp', value: formatEventDateTime(active.applied_at), mono: true },
      { label: 'Sức chứa', value: `${active.event.registered_count}/${active.event.capacity} đã duyệt · còn ${active.event.seats_remaining} chỗ`, mono: true },
      { label: 'Lịch sử tham dự', value: active.applicant_attendance ? `${active.applicant_attendance.checked_in_count} check-in · ${active.applicant_attendance.no_show_count} vắng mặt` : 'Chưa có dữ liệu' },
    ]}
    actions={<>{actionFor(active) ? <Button size="sm" loading={approvingId === active.id} disabled={approvingId !== null} onClick={actionFor(active)}>{active.review.can_approve ? 'Duyệt' : 'Duyệt vượt thứ tự'}</Button> : null}<Button size="sm" variant="secondary" onClick={() => openGrantExtraModal(active)}><PlusCircle className="size-ext-16" aria-hidden="true" /> Cấp suất bổ sung</Button><Button size="sm" variant="destructive-outline" onClick={() => navigate(`/admin/registrations/${active.id}`)}>Từ chối</Button></>}
    detailHref={`/admin/registrations/${active.id}`}
  /> : null;

  if (loading && !result) return <LoadingState label="Đang tải hàng chờ duyệt tham dự..." />;
  if (loadError) return <Alert tone="destructive" title="Không tải được hàng chờ duyệt" action={<Button size="sm" variant="secondary" onClick={load}>Thử lại</Button>}>{loadError}</Alert>;
  if (!result || rows.length === 0) return <EmptyState title={status === 'pending' ? 'Không có đơn đăng ký chờ duyệt' : 'Không có đơn đăng ký nào trong mục này'} description="Khi có người dùng nộp đơn hoặc bộ lọc thay đổi, danh sách sẽ hiển thị tại đây." />;

  const sorting: SortingState = sort.includes('applied_at')
    ? [{ id: 'applied_at', desc: sort.startsWith('-') }]
    : sort.includes('pending_since')
      ? [{ id: 'applied_at', desc: sort.startsWith('-') }]
      : [{ id: 'priority_rank', desc: false }];
  return <ApprovalSplitWorkbench
    hasSelection={Boolean(active)}
    inspector={inspector}
    inspectorOpen={drawerOpen}
    onInspectorOpenChange={setDrawerOpen}
    announcement={undefined}
    shortcuts={{
      approve: active ? actionFor(active) : undefined,
      reject: active ? () => navigate(`/admin/registrations/${active.id}`) : undefined,
      next: () => { const next = rows[Math.min(rows.length - 1, activeIndex + 1)]; if (next) setActiveId(next.id); },
      previous: () => { const previous = rows[Math.max(0, activeIndex - 1)]; if (previous) setActiveId(previous.id); },
    }}
    list={<>
      <DataTable ariaLabel="Hàng chờ duyệt tham dự" caption="Đơn đăng ký theo bộ lọc hiện tại" columns={columns} data={rows} getRowId={(row) => row.id} enableSelection selection={selection} onSelectionChange={setSelection} selectedId={active?.id} onRowOpen={openRow} sorting={sorting} onSortingChange={(next) => { const current = next[0]; if (!current || current.id === 'priority_rank') updateParam({ sort: 'priority' }); else updateParam({ sort: current.desc ? '-applied_at' : 'applied_at' }); }} meta={result.meta} onPageChange={(page) => updateParam({ page: String(page) })} mobileCard={(item, selected) => <article className={`ui-w-full rounded-md border border-solid bg-surface-base p-4 text-left shadow-card ${selected ? 'border-border-focus' : 'border-border-hairline'}`}><button type="button" className="ui-w-full border-0 bg-transparent p-0 text-left outline-hidden focus-visible:shadow-focus" onClick={() => openRow(item)}><div className="ui-flex ui-items-start ui-justify-between ui-gap-3"><div><strong className="text-text-strong">{item.applicant.name}</strong><div className="ui-mt-2 text-sm text-text-muted">{item.event.title}</div></div><ChevronRight className="size-ext-16 shrink-0" aria-hidden="true" /></div><div className="ui-mt-3 ui-flex ui-flex-wrap ui-items-center ui-gap-2"><StatusBadge status={item.status} effectiveStatus={item.effective_status} /><span className="font-mono text-xs text-text-muted">{formatEventDateTime(item.applied_at)}</span></div></button><div className="ui-mt-3 ui-flex ui-flex-wrap ui-gap-2">{item.status === 'pending' && item.event.status === 'published' ? <Button size="lg" aria-label={item.review.can_approve ? 'Duyệt nhanh' : item.review.can_approve_with_priority_override ? 'Duyệt vượt thứ tự' : 'Duyệt nhanh'} disabled={!actionFor(item)} onClick={actionFor(item)}>{item.review.can_approve ? 'Duyệt' : item.review.can_approve_with_priority_override ? 'Duyệt vượt thứ tự' : 'Duyệt'}</Button> : null}<Button size="lg" variant="outline" onClick={() => navigate(`/admin/registrations/${item.id}`)}>Từ chối</Button></div></article>} />
      <BulkActionBar count={Object.keys(selection).filter((id) => selection[id]).length} onClear={() => setSelection({})} />
    </>}
  />;
}
