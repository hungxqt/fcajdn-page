import type { LegacyColumnDef as ColumnDef } from '@tanstack/react-table/legacy';
import type { RowSelectionState, SortingState } from '@tanstack/react-table';
import { ChevronRight } from 'lucide-react';
import { useCallback, useMemo, useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { ApplicantProfileDialog } from '../../../components/admin/ApplicantProfileDialog';
import { DataTable } from '../../../components/admin/data-table/DataTable';
import { ApprovalSplitWorkbench } from '../../../components/admin/workbench/ApprovalSplitWorkbench';
import { Alert } from '../../../components/ui/Alert';
import { Button } from '../../../components/ui/Button';
import { Badge } from '../../../components/ui/Card';
import { Checkbox } from '../../../components/ui/Checkbox';
import { EmptyState, LoadingState } from '../../../components/ui/Feedback';
import { StatusBadge } from '../../../components/ui/status-badge';
import { approveBlockedReasonLabel, formatEventDateTime, formatPendingAge } from '../../../lib/format';
import { moderationBlockedReasonLabel } from '../../../lib/moderationHints';
import type { AdminRegistrationView } from '../../../types/api';
import type { AdminRegistrationsQueueModel } from './useAdminRegistrationsQueue';

export function QueueTable({ model }: { model: AdminRegistrationsQueueModel }) {
  const navigate = useNavigate();
  const {
    status,
    sort,
    result,
    loading,
    loadError,
    approvingId,
    load,
    updateParam,
    handleQuickApprove,
    showSelection,
    effectiveSelectedIds,
    allVisibleSelected,
    setRowSelected,
    setSelectAllVisible,
  } = model;
  const [activeId, setActiveId] = useState<string | null>(null);
  const [drawerOpen, setDrawerOpen] = useState(false);
  const rows = result?.data ?? [];
  const rowSelectionMap = useMemo<RowSelectionState>(
    () => Object.fromEntries(effectiveSelectedIds.map((id) => [id, true])),
    [effectiveSelectedIds],
  );
  const active = rows.find((item) => item.id === activeId) ?? null;
  const activeIndex = active ? rows.findIndex((item) => item.id === active.id) : -1;

  const openRow = (item: AdminRegistrationView) => setActiveId(item.id);
  const actionFor = useCallback((item: AdminRegistrationView) => {
    if (item.review.can_approve) return () => void handleQuickApprove(item);
    return undefined;
  }, [handleQuickApprove]);

  const columns = useMemo<ColumnDef<AdminRegistrationView>[]>(() => [
    { accessorKey: 'applicant.name', header: 'Applicant', enableSorting: false, cell: ({ row }) => <div className="min-w-56"><ApplicantProfileDialog applicant={row.original.applicant} attendance={row.original.applicant_attendance} /><div className="truncate text-sm text-text-muted">{row.original.applicant.email}</div>{!row.original.review.can_approve && approveBlockedReasonLabel(row.original.review.approve_blocked_reason) ? <div className="text-xs text-text-muted">{approveBlockedReasonLabel(row.original.review.approve_blocked_reason)}</div> : null}</div> },
    { accessorKey: 'event.title', header: 'Event', enableSorting: false, cell: ({ row }) => <div className="min-w-48"><div className="font-medium text-text-strong">{row.original.event.title}</div><div className="font-mono text-xs text-text-muted tabular-nums">{row.original.event.registered_count}/{row.original.event.capacity} seats</div>{row.original.application?.answers?.length ? <div className="mt-1"><Badge tone="outline">{row.original.application.answers.length} custom {row.original.application.answers.length === 1 ? 'answer' : 'answers'}</Badge></div> : null}</div> },
    { accessorKey: 'status', header: 'Status', enableSorting: false, cell: ({ row }) => <div className="ui-flex ui-flex-wrap ui-gap-1"><StatusBadge status={row.original.status} effectiveStatus={row.original.effective_status} />{row.original.has_checked_in ? <Badge tone="ink">Checked in</Badge> : null}{row.original.active_restriction?.status === 'active' ? <Badge tone="destructive">Restricted</Badge> : null}</div> },
    { accessorKey: 'applied_at', header: 'Waiting', cell: ({ row }) => <div className="whitespace-nowrap font-mono text-sm text-text-muted tabular-nums">{row.original.pending_age_seconds != null ? formatPendingAge(row.original.pending_age_seconds) : formatEventDateTime(row.original.applied_at)}</div> },
    { id: 'actions', header: 'Actions', enableSorting: false, cell: ({ row }) => <div className="ui-flex ui-flex-nowrap ui-items-center ui-gap-2 whitespace-nowrap" onClick={(event) => event.stopPropagation()}>{row.original.status === 'pending' && row.original.event.status === 'published' ? <Button size="sm" aria-label="Quick approve" title={approveBlockedReasonLabel(row.original.review.approve_blocked_reason) ?? undefined} disabled={!actionFor(row.original) || approvingId !== null} loading={approvingId === row.original.id} onClick={actionFor(row.original)}>Approve</Button> : null}<Button size="sm" variant="outline" onClick={() => navigate(`/admin/registrations/${row.original.id}`)}>Review</Button></div> },
  ], [actionFor, approvingId, navigate]);

  if (loading && !result) return <LoadingState label="Loading attendee review queue..." />;
  if (loadError) return <Alert tone="destructive" title="Could not load the review queue" action={<Button size="sm" variant="secondary" onClick={load}>Try again</Button>}>{loadError}</Alert>;
  if (!result || rows.length === 0) return <EmptyState title={status === 'pending' ? 'No registrations pending review' : 'No registrations in this section'} description="When users submit applications or the filters change, the list appears here." />;

  const sorting: SortingState = [{ id: 'applied_at', desc: sort.startsWith('-') }];
  return <ApprovalSplitWorkbench
    hasSelection={Boolean(active)}
    showInspector={false}
    inspector={null}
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
      <DataTable
        ariaLabel="Attendee review queue"
        caption="Registrations for the current filters"
        columns={columns}
        data={rows}
        getRowId={(row) => row.id}
        selectedId={active?.id}
        onRowOpen={openRow}
        enableSelection={showSelection}
        selection={rowSelectionMap}
        canSelectRow={(row) =>
          status === 'registered'
            ? row.status === 'registered' && Boolean(row.review?.can_reject)
            : row.status === 'pending' && row.review?.approve_blocked_reason !== 'own_application'
        }
        getSelectionLabel={(row) => `Select application from ${row.applicant.name}`}
        onRowSelectionToggle={(row, checked) => setRowSelected(row.id, checked)}
        selectAllChecked={allVisibleSelected}
        onSelectAll={(checked) => setSelectAllVisible(checked)}
        selectAllLabel="Select all visible applications"
        sorting={sorting}
        onSortingChange={(next) => { const current = next[0]; updateParam({ sort: current?.desc ? '-applied_at' : 'applied_at' }); }}
        meta={result.meta}
        onPageChange={(page) => updateParam({ page: String(page) })}
        mobileCard={(item, selected) => {
          const isOwnApplication =
            item.review?.approve_blocked_reason === 'own_application' ||
            item.review?.reject_blocked_reason === 'own_application';
          const canSelectItem =
            status === 'registered'
              ? item.status === 'registered' && Boolean(item.review?.can_reject)
              : item.status === 'pending' && !isOwnApplication;
          const blockedReason =
            status === 'registered'
              ? moderationBlockedReasonLabel(item.review?.reject_blocked_reason, 'attendee', 'reject')
              : isOwnApplication
                ? 'Own application'
                : null;
          const isSelected = effectiveSelectedIds.includes(item.id);
          return (
            <article className={`ui-w-full rounded-md border border-solid bg-surface-base p-4 text-left shadow-card ${selected ? 'border-border-focus' : 'border-border-hairline'}`}>
              {showSelection ? (
                <div className="ui-mb-3 ui-flex ui-items-center ui-justify-between">
                  <label className="ui-flex ui-items-center ui-gap-2 text-sm font-medium text-text-strong">
                    <Checkbox
                      className="ui-touch-target"
                      aria-label={`Select application from ${item.applicant.name}`}
                      checked={isSelected}
                      disabled={!canSelectItem}
                      onCheckedChange={(checked) => setRowSelected(item.id, checked === true)}
                    />
                    {blockedReason ?? 'Select for batch review'}
                  </label>
                </div>
              ) : null}
              <button
                type="button"
                className="ui-w-full border-0 bg-transparent p-0 text-left outline-hidden focus-visible:shadow-focus"
                onClick={() => openRow(item)}
              >
                <div className="ui-flex ui-items-start ui-justify-between ui-gap-3">
                  <div className="min-w-0 wrap-anywhere">
                    <strong className="text-text-strong">{item.applicant.name}</strong>
                    <div className="ui-mt-2 text-sm text-text-muted">{item.event.title}</div>
                  </div>
                  <ChevronRight className="size-ext-16 shrink-0" aria-hidden="true" />
                </div>
                <div className="ui-mt-3 ui-flex ui-flex-wrap ui-items-center ui-gap-2">
                  <StatusBadge status={item.status} effectiveStatus={item.effective_status} />
                  <span className="font-mono text-xs text-text-muted">{formatEventDateTime(item.applied_at)}</span>
                </div>
              </button>
              <div className="ui-mt-3 ui-flex ui-flex-wrap ui-gap-2">{item.status === 'pending' && item.event.status === 'published' && actionFor(item) ? <Button size="lg" aria-label="Quick approve" disabled={!actionFor(item)} onClick={actionFor(item)}>Approve</Button> : null}<Button size="lg" variant="outline" onClick={() => navigate(`/admin/registrations/${item.id}`)}>Review</Button></div>
            </article>
          );
        }}
      />
    </>}
  />;
}
