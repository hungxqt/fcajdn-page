import type { LegacyColumnDef as ColumnDef } from '@tanstack/react-table/legacy';
import type { RowSelectionState, SortingState } from '@tanstack/react-table';
import { Ban, ChevronRight } from 'lucide-react';
import { useCallback, useMemo, useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { ApplicantProfileDialog } from '../../../components/admin/ApplicantProfileDialog';
import { DataTable } from '../../../components/admin/data-table/DataTable';
import { useAdminMobileLayout } from '../../../components/admin/useAdminMobileLayout';
import { ApprovalSplitWorkbench } from '../../../components/admin/workbench/ApprovalSplitWorkbench';
import { Alert } from '../../../components/ui/Alert';
import { Button } from '../../../components/ui/Button';
import { Badge } from '../../../components/ui/Card';
import { Checkbox } from '../../../components/ui/Checkbox';
import { EmptyState, LoadingState } from '../../../components/ui/Feedback';
import { PaginatedList } from '../../../components/ui/PaginatedList';
import { StatusBadge } from '../../../components/ui/status-badge';
import { approveBlockedReasonLabel, displayDayInVietnamTime, formatEventDateTime, formatPendingAge } from '../../../lib/format';
import { moderationBlockedReasonLabel } from '../../../lib/moderationHints';
import type { AdminRegistrationView } from '../../../types/api';
import type { AdminRegistrationsQueueModel } from './useAdminRegistrationsQueue';

// Status holds one badge; Actions fits Approve + Review at 1024 px with the admin sidebar.
const QUEUE_COLUMN_WIDTHS = { status: 'w-40', applied_at: 'w-26', actions: 'w-44' };

function answerCount(item: AdminRegistrationView) {
  const count = item.application?.answers?.length ?? 0;
  return count ? `${count} custom ${count === 1 ? 'answer' : 'answers'}` : undefined;
}

function ApprovalBlockedIcon({ item }: { item: AdminRegistrationView }) {
  const reason = item.status === 'pending' ? approveBlockedReasonLabel(item.review.approve_blocked_reason) : null;
  if (!reason) return null;
  return (
    <span className="inline-flex shrink-0 text-text-muted" title={`Approval blocked: ${reason}`} data-testid="approval-blocked">
      <Ban className="size-ext-16" aria-hidden="true" />
      <span className="sr-only">Approval blocked: {reason}</span>
    </span>
  );
}

function QueueStatus({ item }: { item: AdminRegistrationView }) {
  return (
    <div className="ui-flex ui-flex-wrap ui-gap-1">
      <StatusBadge className="whitespace-nowrap px-2" status={item.status} effectiveStatus={item.effective_status} />
      {item.has_checked_in ? <Badge className="whitespace-nowrap" tone="ink">Checked in</Badge> : null}
      {item.active_restriction?.status === 'active' ? <Badge className="whitespace-nowrap" tone="destructive">Restricted</Badge> : null}
    </div>
  );
}

function Waiting({ item }: { item: AdminRegistrationView }) {
  const date = formatEventDateTime(item.applied_at);
  return (
    <span className="min-w-0 truncate text-xs text-text-muted tabular-nums" title={date}>
      {formatPendingAge(item.pending_age_seconds) ?? displayDayInVietnamTime(item.applied_at) ?? date}
    </span>
  );
}

export function QueueTable({ model }: { model: AdminRegistrationsQueueModel }) {
  const navigate = useNavigate();
  const mobile = useAdminMobileLayout();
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
    canSelectRow,
    effectiveSelectedIds,
    allVisibleSelected,
    setRowSelected,
    setSelectAllVisible,
    eventIdParam,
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
    if (item.status === 'pending' && item.review.can_approve) return () => void handleQuickApprove(item);
    return undefined;
  }, [handleQuickApprove]);

  const columns = useMemo<ColumnDef<AdminRegistrationView>[]>(() => {
    const applicant: ColumnDef<AdminRegistrationView> = {
      accessorKey: 'applicant.name', header: 'Applicant', enableSorting: false,
      cell: ({ row: { original: item } }) => (
        <div className="min-w-0">
          <div className="flex min-w-0 items-center gap-1">
            <span className="min-w-0"><ApplicantProfileDialog compact applicant={item.applicant} attendance={item.applicant_attendance} /></span>
            <ApprovalBlockedIcon item={item} />
          </div>
          <div className="truncate text-xs text-text-muted" title={item.applicant.email}>{item.applicant.email}</div>
          {eventIdParam && answerCount(item) ? <div className="truncate text-xs text-text-muted">{answerCount(item)}</div> : null}
        </div>
      ),
    };
    const event: ColumnDef<AdminRegistrationView> = {
      accessorKey: 'event.title', header: 'Event', enableSorting: false,
      cell: ({ row: { original: item } }) => {
        const details = [`${item.event.registered_count}/${item.event.capacity} seats`, answerCount(item)].filter(Boolean).join(' · ');
        return (
          <div>
            <div className="truncate text-sm font-medium text-text-strong" title={item.event.title}>{item.event.title}</div>
            <div className="truncate text-xs text-text-muted tabular-nums" title={details}>{details}</div>
          </div>
        );
      },
    };
    return [
      applicant,
      ...(eventIdParam ? [] : [event]),
      { accessorKey: 'status', header: 'Status', enableSorting: false, cell: ({ row }) => <QueueStatus item={row.original} /> },
      {
        accessorKey: 'applied_at', header: status === 'pending' ? 'Waiting' : 'Applied',
        cell: ({ row }) => <div className="flex"><Waiting item={row.original} /></div>,
      },
      {
        id: 'actions', header: 'Actions', enableSorting: false,
        cell: ({ row: { original: item } }) => (
          <div className="ui-flex ui-items-center gap-1 whitespace-nowrap" onClick={(event) => event.stopPropagation()}>
            {item.status === 'pending' && item.event.status === 'published' ? (
              <Button size="sm" className="px-2" aria-label="Quick approve"
                title={approveBlockedReasonLabel(item.review.approve_blocked_reason) ?? undefined}
                disabled={!actionFor(item) || approvingId !== null} loading={approvingId === item.id} onClick={actionFor(item)}>
                Approve
              </Button>
            ) : null}
            <Button size="sm" className="px-2" variant="outline" onClick={() => navigate(`/admin/registrations/${item.id}`)}>Review</Button>
          </div>
        ),
      },
    ];
  }, [actionFor, approvingId, eventIdParam, navigate, status]);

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
    list={<PaginatedList
      meta={result.meta}
      onPageChange={(page) => updateParam({ page: String(page) })}
      buttonSize={mobile ? 'lg' : 'sm'}
    >
      <DataTable
        ariaLabel="Attendee review queue"
        fixedLayout
        columnWidthClassNames={QUEUE_COLUMN_WIDTHS}
        className="min-w-0 gap-2 [&_th]:px-2 [&_td]:px-2 [&_td]:py-2 [&_th_button]:px-0"
        caption="Registrations for the current filters"
        columns={columns}
        data={rows}
        getRowId={(row) => row.id}
        selectedId={active?.id}
        onRowOpen={openRow}
        enableSelection={showSelection}
        selection={rowSelectionMap}
        canSelectRow={canSelectRow}
        getSelectionLabel={(row) => `Select application from ${row.applicant.name}`}
        onRowSelectionToggle={(row, checked) => setRowSelected(row.id, checked)}
        selectAllChecked={allVisibleSelected}
        onSelectAll={(checked) => setSelectAllVisible(checked)}
        selectAllLabel="Select all visible applications"
        sorting={sorting}
        onSortingChange={(next) => { const current = next[0]; updateParam({ sort: current?.desc ? '-applied_at' : 'applied_at' }); }}
        mobileCard={(item, selected) => {
          const isOwnApplication =
            item.review?.approve_blocked_reason === 'own_application' ||
            item.review?.reject_blocked_reason === 'own_application';
          const blockedReason =
            status === 'registered'
              ? moderationBlockedReasonLabel(item.review?.reject_blocked_reason, 'attendee', 'reject')
              : isOwnApplication
                ? 'Own application'
                : null;
          const isSelected = effectiveSelectedIds.includes(item.id);
          return (
            <article className={`ui-w-full min-w-0 rounded-md border border-solid bg-surface-base p-2 text-left shadow-card ${selected ? 'border-border-focus' : 'border-border-hairline'}`}>
              <div className="flex min-w-0 items-center gap-3" data-testid="queue-card-header">
                {showSelection && (status !== 'all' || item.status === 'pending') ? (
                  <div className="grid min-h-11 w-11 shrink-0 place-items-center" title={blockedReason ?? undefined}>
                    <Checkbox
                      className="ui-touch-target"
                      aria-label={`Select application from ${item.applicant.name}`}
                      checked={isSelected}
                      disabled={!canSelectRow(item)}
                      onCheckedChange={(checked) => setRowSelected(item.id, checked === true)}
                    />
                  </div>
                ) : null}
                <button
                  type="button"
                  className="flex min-h-11 min-w-0 flex-1 items-center justify-between gap-1 border-0 bg-transparent p-0 text-left outline-hidden focus-visible:shadow-focus"
                  onClick={() => openRow(item)}
                >
                  <strong className="truncate text-text-strong" title={item.applicant.name}>{item.applicant.name}</strong>
                  <ChevronRight className="size-ext-16 shrink-0" aria-hidden="true" />
                </button>
              </div>
              {!eventIdParam ? <div className="truncate text-sm text-text-muted" title={item.event.title}>{item.event.title}</div> : null}
              <div className="mt-1 flex min-w-0 items-center gap-2">
                <StatusBadge className="shrink-0 whitespace-nowrap px-2" status={item.status} effectiveStatus={item.effective_status} />
                <Waiting item={item} />
              </div>
              <div className="mt-1 flex flex-wrap items-center gap-2">
                {item.status === 'pending' && item.event.status === 'published' && actionFor(item) ? (
                  <Button size="sm" className="min-h-11" aria-label="Quick approve" disabled={approvingId !== null}
                    loading={approvingId === item.id} onClick={actionFor(item)}>Approve</Button>
                ) : null}
                <Button size="sm" className="min-h-11" variant="outline" onClick={() => navigate(`/admin/registrations/${item.id}`)}>Review</Button>
                {blockedReason ? <Badge tone="outline">{blockedReason}</Badge> : null}
              </div>
            </article>
          );
        }}
      />
    </PaginatedList>}
  />;
}
