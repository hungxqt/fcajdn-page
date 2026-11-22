import type { LegacyColumnDef as ColumnDef } from '@tanstack/react-table/legacy';
import type { SortingState } from '@tanstack/react-table';
import { ChevronRight } from 'lucide-react';
import { useCallback, useMemo, useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { ApplicantAttendanceBadge } from '../../../components/admin/ApplicantAttendanceBadge';
import { ApplicantProfileLinks, ApplicantProfileSummary } from '../../../components/admin/ApplicantProfileSummary';
import { cloudExperienceLabel, occupationLabel } from '../../../components/admin/applicantProfileLabels';
import { DataTable } from '../../../components/admin/data-table/DataTable';
import { ApplicantInspectorPanel } from '../../../components/admin/workbench/ApplicantInspectorPanel';
import { ApprovalSplitWorkbench } from '../../../components/admin/workbench/ApprovalSplitWorkbench';
import { Alert } from '../../../components/ui/Alert';
import { Button } from '../../../components/ui/Button';
import { EmptyState, LoadingState } from '../../../components/ui/Feedback';
import { StatusBadge } from '../../../components/ui/status-badge';
import { approveBlockedReasonLabel, formatEventDateTime, formatPendingAge } from '../../../lib/format';
import type { AdminRegistrationView } from '../../../types/api';
import type { AdminRegistrationsQueueModel } from './useAdminRegistrationsQueue';

export function QueueTable({ model }: { model: AdminRegistrationsQueueModel }) {
  const navigate = useNavigate();
  const { status, sort, result, loading, loadError, approvingId, load, updateParam, handleQuickApprove } = model;
  const [activeId, setActiveId] = useState<string | null>(null);
  const [drawerOpen, setDrawerOpen] = useState(false);
  const rows = result?.data ?? [];
  const active = rows.find((item) => item.id === activeId) ?? null;
  const activeIndex = active ? rows.findIndex((item) => item.id === active.id) : -1;

  const openRow = (item: AdminRegistrationView) => { setActiveId(item.id); if (window.innerWidth < 1024) setDrawerOpen(true); };
  const actionFor = useCallback((item: AdminRegistrationView) => {
    if (item.review.can_approve) return () => void handleQuickApprove(item);
    return undefined;
  }, [handleQuickApprove]);

  const columns = useMemo<ColumnDef<AdminRegistrationView>[]>(() => [
    { accessorKey: 'applicant.name', header: 'Applicant', enableSorting: false, cell: ({ row }) => <div className="max-w-64 whitespace-normal"><strong className="text-text-strong">{row.original.applicant.name}</strong><div className="break-all text-xs text-text-muted">{row.original.applicant.email}</div>{!row.original.review.can_approve && approveBlockedReasonLabel(row.original.review.approve_blocked_reason) ? <div className="ui-mt-2 text-xs text-text-muted">{approveBlockedReasonLabel(row.original.review.approve_blocked_reason)}</div> : null}<div className="ui-mt-2"><ApplicantAttendanceBadge compact applicantId={row.original.applicant.id} attendance={row.original.applicant_attendance} /></div></div> },
    { id: 'profile', header: 'Profile', enableSorting: false, cell: ({ row }) => <div className="max-w-64 whitespace-normal"><ApplicantProfileSummary applicant={row.original.applicant} /></div> },
    { accessorKey: 'event.title', header: 'Event', enableSorting: false, cell: ({ row }) => <div className="max-w-64 whitespace-normal"><strong>{row.original.event.title}</strong><div className="ui-mt-2 font-mono text-xs text-text-muted tabular-nums">{row.original.event.registered_count}/{row.original.event.capacity} target capacity</div></div> },
    { accessorKey: 'status', header: 'Status', enableSorting: false, cell: ({ row }) => <StatusBadge status={row.original.status} effectiveStatus={row.original.effective_status} /> },
    { accessorKey: 'applied_at', header: 'Application age', cell: ({ row }) => <div className="font-mono text-xs text-text-muted tabular-nums">{row.original.pending_age_seconds != null ? formatPendingAge(row.original.pending_age_seconds) : formatEventDateTime(row.original.applied_at)}</div> },
    { id: 'actions', header: 'Actions', enableSorting: false, cell: ({ row }) => <div className="ui-flex ui-flex-col ui-gap-2" onClick={(event) => event.stopPropagation()}>{row.original.status === 'pending' && row.original.event.status === 'published' ? <Button size="sm" aria-label="Quick approve" disabled={!actionFor(row.original) || approvingId !== null} loading={approvingId === row.original.id} onClick={actionFor(row.original)}>Approve</Button> : null}<Button size="sm" variant="outline" onClick={() => navigate(`/admin/registrations/${row.original.id}`)}>Review</Button></div> },
  ], [actionFor, approvingId, navigate]);

  const inspector = active ? <ApplicantInspectorPanel
    title={active.applicant.name}
    subtitle={active.applicant.email}
    warning={approveBlockedReasonLabel(active.review.approve_blocked_reason) ?? undefined}
    fields={[
      { label: 'Event', value: active.event.title },
      { label: 'Occupation', value: occupationLabel(active.applicant) },
      { label: 'Cloud experience', value: cloudExperienceLabel(active.applicant.cloud_experience_band) },
      { label: 'Profile links', value: <ApplicantProfileLinks applicant={active.applicant} /> },
      { label: 'Reason for attending', value: active.application?.reason?.trim() || 'Direct registration (earlier version)' },
      { label: 'Submitted', value: formatEventDateTime(active.applied_at), mono: true },
      { label: 'Target capacity', value: `${active.event.registered_count}/${active.event.capacity}`, mono: true },
      { label: 'Attendance history', value: active.applicant_attendance ? `${active.applicant_attendance.checked_in_count} check-ins · ${active.applicant_attendance.no_show_count} no-shows` : 'No data yet' },
    ]}
    actions={<>{actionFor(active) ? <Button size="sm" loading={approvingId === active.id} disabled={approvingId !== null} onClick={actionFor(active)}>Approve</Button> : null}<Button size="sm" variant="destructive-outline" onClick={() => navigate(`/admin/registrations/${active.id}`)}>Review</Button></>}
    detailHref={`/admin/registrations/${active.id}`}
  /> : null;

  if (loading && !result) return <LoadingState label="Loading attendee review queue..." />;
  if (loadError) return <Alert tone="destructive" title="Could not load the review queue" action={<Button size="sm" variant="secondary" onClick={load}>Try again</Button>}>{loadError}</Alert>;
  if (!result || rows.length === 0) return <EmptyState title={status === 'pending' ? 'No registrations pending review' : 'No registrations in this section'} description="When users submit applications or the filters change, the list appears here." />;

  const sorting: SortingState = [{ id: 'applied_at', desc: sort.startsWith('-') }];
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
      <DataTable ariaLabel="Attendee review queue" caption="Registrations for the current filters" columns={columns} data={rows} getRowId={(row) => row.id} selectedId={active?.id} onRowOpen={openRow} sorting={sorting} onSortingChange={(next) => { const current = next[0]; updateParam({ sort: current?.desc ? '-applied_at' : 'applied_at' }); }} meta={result.meta} onPageChange={(page) => updateParam({ page: String(page) })} mobileCard={(item, selected) => <article className={`ui-w-full rounded-md border border-solid bg-surface-base p-4 text-left shadow-card ${selected ? 'border-border-focus' : 'border-border-hairline'}`}><button type="button" className="ui-w-full border-0 bg-transparent p-0 text-left outline-hidden focus-visible:shadow-focus" onClick={() => openRow(item)}><div className="ui-flex ui-items-start ui-justify-between ui-gap-3"><div><strong className="text-text-strong">{item.applicant.name}</strong><div className="ui-mt-2 text-sm text-text-muted">{item.event.title}</div></div><ChevronRight className="size-ext-16 shrink-0" aria-hidden="true" /></div><div className="ui-mt-3 ui-flex ui-flex-wrap ui-items-center ui-gap-2"><StatusBadge status={item.status} effectiveStatus={item.effective_status} /><span className="font-mono text-xs text-text-muted">{formatEventDateTime(item.applied_at)}</span></div></button><div className="ui-mt-3 ui-flex ui-flex-wrap ui-gap-2">{item.status === 'pending' && item.event.status === 'published' && actionFor(item) ? <Button size="lg" aria-label="Quick approve" disabled={!actionFor(item)} onClick={actionFor(item)}>Approve</Button> : null}<Button size="lg" variant="outline" onClick={() => navigate(`/admin/registrations/${item.id}`)}>Review</Button></div></article>} />
    </>}
  />;
}
