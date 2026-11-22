import { useMemo, useState } from 'react';
import { Link } from 'react-router-dom';
import { Check, Clock, Download, Search, X } from 'lucide-react';
import { Alert } from '../ui/Alert';
import { Button } from '../ui/Button';
import { Badge, Card } from '../ui/Card';
import { EmptyState, LoadingState } from '../ui/Feedback';
import { Pagination } from '../ui/Pagination';
import { BatchReviewModal } from './BatchReviewModal';
import { useI18n } from '../../i18n/I18nContext';
import {
  capacitySourceLabel,
  computeEffectiveRegistrationStatus,
  formatCheckInRosterStatus,
  formatEventDateTime,
  registrationStatusBadgeTone,
  registrationStatusLabel,
} from '../../lib/format';
import type {
  AttendeeListResponse,
  AttendeeView,
  BatchReviewDecision,
  BatchReviewRegistrationsView,
  EventView,
  RegistrationStatus,
} from '../../types/api';

const MAX_BATCH_REVIEW = 50;

export function AdminEventAttendeesTab({
  event,
  attendees,
  attendeesLoading,
  attendeeStatus,
  attendeeStaleOnly = false,
  attendeeSearchInput,
  attendeeSort,
  csvInclude,
  exportingCsv,
  generalRegisteredCount,
  onSearchInputChange,
  onStatusChange,
  onToggleStaleOnly,
  onFilterStalePending,
  onSortChange,
  onCsvIncludeChange,
  onExportRosterCsv,
  onPageChange,
  onBatchRefresh,
}: {
  event: EventView;
  attendees: AttendeeListResponse | null;
  attendeesLoading: boolean;
  attendeeStatus: RegistrationStatus;
  attendeeStaleOnly?: boolean;
  attendeeSearchInput: string;
  attendeeSort: '-applied_at' | 'applied_at';
  csvInclude: 'confirmed' | 'all';
  exportingCsv: boolean;
  generalRegisteredCount?: number;
  onSearchInputChange: (val: string) => void;
  onStatusChange: (status: RegistrationStatus) => void;
  onToggleStaleOnly?: () => void;
  onFilterStalePending?: () => void;
  onSortChange: (sort: '-applied_at' | 'applied_at') => void;
  onCsvIncludeChange: (include: 'confirmed' | 'all') => void;
  onExportRosterCsv: () => void;
  onPageChange: (page: number) => void;
  onBatchRefresh?: () => Promise<void> | void;
}) {
  const { t } = useI18n();
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [batchDecision, setBatchDecision] = useState<BatchReviewDecision | null>(null);
  const [batchFeedback, setBatchFeedback] = useState<string | null>(null);
  const [selectionNotice, setSelectionNotice] = useState<string | null>(null);

  const stalePendingCount = attendees?.summary?.stale_pending_count ?? 0;
  const showSelection = attendeeStatus === 'pending';
  const staleFilterActive = attendeeStatus === 'pending' && attendeeStaleOnly;

  const selectableRows = useMemo(
    () =>
      showSelection
        ? (attendees?.data ?? []).filter(
            (row) =>
              row.status === 'pending' &&
              row.review?.approve_blocked_reason !== 'own_application',
          )
        : [],
    [attendees?.data, showSelection],
  );

  const selectableById = useMemo(
    () => new Map(selectableRows.map((row) => [row.id, row])),
    [selectableRows],
  );

  const effectiveSelectedIds = useMemo(
    () => (showSelection ? selectedIds.filter((id) => selectableById.has(id)) : []),
    [selectedIds, selectableById, showSelection],
  );

  const selectedRows = useMemo(
    () =>
      effectiveSelectedIds
        .map((id) => selectableById.get(id))
        .filter((row): row is AttendeeView => Boolean(row)),
    [effectiveSelectedIds, selectableById],
  );

  const extraSlotSelectedCount = selectedRows.filter(
    (row) => row.capacity_source === 'targeted_extra',
  ).length;
  const generalSelectedCount = selectedRows.length - extraSlotSelectedCount;

  const allVisibleSelected =
    selectableRows.length > 0 &&
    selectableRows.every((row) => effectiveSelectedIds.includes(row.id));

  const clearSelection = () => {
    setSelectedIds([]);
    setSelectionNotice(null);
  };

  const toggleRow = (id: string) => {
    if (effectiveSelectedIds.includes(id)) {
      setSelectedIds(effectiveSelectedIds.filter((item) => item !== id));
      setSelectionNotice(null);
      return;
    }
    if (effectiveSelectedIds.length >= MAX_BATCH_REVIEW) {
      setSelectionNotice(t('admin.events.attendeesTab.maxBatchNotice', { max: MAX_BATCH_REVIEW }));
      return;
    }
    setSelectedIds([...effectiveSelectedIds, id]);
    setSelectionNotice(null);
  };

  const toggleSelectAllVisible = () => {
    if (allVisibleSelected) {
      setSelectedIds([]);
      setSelectionNotice(null);
      return;
    }
    const nextIds = selectableRows.slice(0, MAX_BATCH_REVIEW).map((row) => row.id);
    setSelectedIds(nextIds);
    if (selectableRows.length > MAX_BATCH_REVIEW) {
      setSelectionNotice(
        t('admin.events.attendeesTab.selectMaxNotice', { max: MAX_BATCH_REVIEW }),
      );
    } else {
      setSelectionNotice(null);
    }
  };

  const handleBatchSuccess = async (res: BatchReviewRegistrationsView) => {
    setBatchDecision(null);
    clearSelection();
    if (res.decision === 'approve') {
      const alreadyNote =
        res.already_target_count > 0
          ? t('admin.events.attendeesTab.alreadyApprovedNote', {
              count: res.already_target_count,
            })
          : '';
      setBatchFeedback(
        t('admin.events.attendeesTab.batchApprovedMsg', {
          count: res.approved_count,
          total: res.processed_count,
          alreadyNote,
        }),
      );
    } else {
      const alreadyNote =
        res.already_target_count > 0
          ? t('admin.events.attendeesTab.alreadyRejectedNote', {
              count: res.already_target_count,
            })
          : '';
      const promotedNote =
        res.waitlist_promoted_count > 0
          ? t('admin.events.attendeesTab.waitlistPromotedNote', {
              count: res.waitlist_promoted_count,
            })
          : '';
      setBatchFeedback(
        t('admin.events.attendeesTab.batchRejectedMsg', {
          count: res.rejected_count,
          total: res.processed_count,
          alreadyNote,
          promotedNote,
        }),
      );
    }
    await onBatchRefresh?.();
  };

  return (
    <div className="flex flex-col gap-4">
      {stalePendingCount > 0 ? (
        <Alert
          tone="warning"
          title={t('admin.events.attendeesTab.staleAlertTitle')}
          action={
            !staleFilterActive ? (
              <Button
                size="sm"
                variant="outline"
                onClick={() => {
                  clearSelection();
                  if (onFilterStalePending) {
                    onFilterStalePending();
                  } else {
                    onStatusChange('pending');
                  }
                }}
              >
                {t('admin.events.attendeesTab.filterOver48hBtn')}
              </Button>
            ) : undefined
          }
        >
          {t('admin.events.attendeesTab.staleBodyBefore')}
          <strong className="tabular-nums">{stalePendingCount}</strong>
          {t('admin.events.attendeesTab.staleBodyAfter')}
        </Alert>
      ) : null}

      {batchFeedback ? <Alert tone="success">{batchFeedback}</Alert> : null}
      {selectionNotice ? <Alert tone="info">{selectionNotice}</Alert> : null}

      <Card compact>
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex flex-wrap items-center gap-2">
            <div className="search-field-wrap">
              <Search size={15} className="search-field-icon" aria-hidden="true" />
              <input
                type="search"
                aria-label={t('admin.events.attendeesTab.searchAria')}
                className="input input-with-search-icon"
                placeholder={t('admin.events.attendeesTab.searchPlaceholder')}
                value={attendeeSearchInput}
                onChange={(e) => {
                  clearSelection();
                  onSearchInputChange(e.target.value);
                }}
              />
            </div>

            <select
              aria-label={t('admin.events.attendeesTab.filterStatusAria')}
              className="select select-inline"
              value={attendeeStatus}
              onChange={(e) => {
                clearSelection();
                onStatusChange(e.target.value as RegistrationStatus);
              }}
            >
              {attendees?.summary?.waitlisted !== undefined ? (
                <option value="waitlisted">
                  {t('admin.events.attendeesTab.optWaitlistedCount', {
                    count: attendees.summary.waitlisted,
                  })}
                </option>
              ) : null}
              <option value="pending">
                {t('admin.events.attendeesTab.optPending')}
                {attendees?.summary ? ` (${attendees.summary.pending})` : ''}
              </option>
              <option value="registered">
                {t('admin.events.attendeesTab.optRegistered')}
                {attendees?.summary ? ` (${attendees.summary.registered})` : ''}
              </option>
              <option value="rejected">
                {t('admin.events.attendeesTab.optRejected')}
                {attendees?.summary ? ` (${attendees.summary.rejected})` : ''}
              </option>
              <option value="cancelled">
                {t('admin.events.attendeesTab.optCancelled')}
                {attendees?.summary ? ` (${attendees.summary.cancelled})` : ''}
              </option>
            </select>

            <select
              aria-label={t('admin.events.attendeesTab.sortAria')}
              className="select select-inline"
              value={attendeeSort}
              onChange={(e) => {
                clearSelection();
                onSortChange(e.target.value as '-applied_at' | 'applied_at');
              }}
            >
              <option value="-applied_at">{t('admin.events.attendeesTab.sortNewest')}</option>
              <option value="applied_at">{t('admin.events.attendeesTab.sortOldest')}</option>
            </select>

            {onToggleStaleOnly ? (
              <button
                type="button"
                className="filter-chip"
                aria-pressed={staleFilterActive}
                onClick={() => {
                  clearSelection();
                  onToggleStaleOnly();
                }}
              >
                <Clock size={14} aria-hidden="true" />
                <span>
                  {t('admin.events.attendeesTab.staleChipLabel')}
                  {stalePendingCount > 0 ? ` (${stalePendingCount})` : ''}
                </span>
              </button>
            ) : null}

            {attendees?.summary ? (
              <Badge tone="neutral" className="tabular-nums">
                {t('admin.events.attendeesTab.checkedInSummary', {
                  checked: attendees.summary.checked_in ?? 0,
                  registered: attendees.summary.registered,
                })}
              </Badge>
            ) : null}
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <select
              aria-label={t('admin.events.attendeesTab.csvScopeAria')}
              className="select select-inline"
              value={csvInclude}
              onChange={(e) => onCsvIncludeChange(e.target.value as 'confirmed' | 'all')}
            >
              <option value="confirmed">{t('admin.events.attendeesTab.csvConfirmed')}</option>
              <option value="all">{t('admin.events.attendeesTab.csvAll')}</option>
            </select>
            <Button
              variant="outline"
              size="sm"
              loading={exportingCsv}
              onClick={onExportRosterCsv}
            >
              <Download size={14} aria-hidden="true" />
              {t('admin.events.attendeesTab.exportCsvBtn')}
            </Button>
            <Link
              to={`/admin/registrations?event_id=${encodeURIComponent(event.id)}`}
              className="btn btn-outline btn-sm"
            >
              {t('admin.events.attendeesTab.openQueueLink')}
            </Link>
          </div>
        </div>
      </Card>

      {attendeesLoading && !attendees ? (
        <LoadingState label={t('admin.events.attendeesTab.loading')} />
      ) : !attendees || attendees.data.length === 0 ? (
        <EmptyState title={t('admin.events.attendeesTab.emptyTitle')} />
      ) : (
        <>
          <div className="table-wrap" tabIndex={0} role="region" aria-label={t('tables.regions.eventAttendees')}>
            <table className="table table-responsive-cards">
              <thead>
                <tr>
                  {showSelection ? (
                    <th scope="col" className="table-checkbox-col">
                      <input
                        type="checkbox"
                        className="table-checkbox"
                        aria-label={t('admin.events.attendeesTab.selectAllAria')}
                        checked={allVisibleSelected}
                        disabled={selectableRows.length === 0}
                        onChange={toggleSelectAllVisible}
                      />
                    </th>
                  ) : null}
                  <th scope="col">{t('tables.cols.fullName')}</th>
                  <th scope="col">{t('tables.cols.email')}</th>
                  <th scope="col">{t('tables.cols.status')}</th>
                  <th scope="col">{t('tables.cols.checkIn')}</th>
                  <th scope="col">{t('tables.cols.reason')}</th>
                  <th scope="col">{t('tables.cols.time')}</th>
                  <th scope="col">{t('tables.cols.actions')}</th>
                </tr>
              </thead>
              <tbody>
                {attendees.data.map((row) => {
                  const effectiveStatus = computeEffectiveRegistrationStatus(
                    row.status,
                    event.status,
                    event.starts_at,
                    row.effective_status,
                  );
                  const sourceBadge =
                    row.capacity_source === 'targeted_extra'
                      ? capacitySourceLabel(row.capacity_source)
                      : null;
                  const reasonText = row.application?.reason?.trim();
                  const reasonChars = reasonText ? Array.from(reasonText) : [];
                  const previewReason =
                    reasonChars.length > 90
                      ? `${reasonChars.slice(0, 90).join('')}…`
                      : reasonText;
                  const isOwnApplication =
                    row.review?.approve_blocked_reason === 'own_application';
                  const isSelected = effectiveSelectedIds.includes(row.id);

                  return (
                    <tr key={row.id}>
                      {showSelection ? (
                        <td data-label={t('tables.cols.select')} className="table-checkbox-col">
                          <input
                            type="checkbox"
                            className="table-checkbox"
                            aria-label={t('admin.events.attendeesTab.selectRowAria', {
                              name: row.attendee.name,
                            })}
                            checked={isSelected}
                            disabled={row.status !== 'pending' || isOwnApplication}
                            title={
                              isOwnApplication
                                ? t('admin.events.attendeesTab.ownAppTitle')
                                : undefined
                            }
                            onChange={() => toggleRow(row.id)}
                          />
                        </td>
                      ) : null}
                      <td data-label={t('tables.cols.fullName')} className="font-medium">{row.attendee.name}</td>
                      <td data-label={t('tables.cols.email')}>{row.attendee.email ?? t('common.emptyDash')}</td>
                      <td data-label={t('tables.cols.status')}>
                        <div className="flex items-center gap-1 flex-wrap">
                          <Badge tone={registrationStatusBadgeTone(effectiveStatus)}>
                            {registrationStatusLabel(effectiveStatus, row.status)}
                          </Badge>
                          {sourceBadge ? <Badge tone="outline">{sourceBadge}</Badge> : null}
                        </div>
                      </td>
                      <td data-label={t('tables.cols.checkIn')}>
                        {row.checked_in_at ? (
                          <Badge tone="ink" className="tabular-nums">
                            {formatCheckInRosterStatus(row.checked_in_at, row.check_in_method)}
                          </Badge>
                        ) : (
                          <span className="text-xs text-muted">
                            {t('admin.events.attendeesTab.checkInPending')}
                          </span>
                        )}
                      </td>
                      <td data-label={t('tables.cols.reason')} className="text-xs text-muted cell-max-260">
                        {previewReason || t('admin.events.attendeesTab.legacyDirectReg')}
                      </td>
                      <td data-label={t('tables.cols.time')} className="tabular-nums text-xs text-muted">
                        {row.applied_at ? (
                          <div>
                            {t('admin.events.attendeesTab.appliedAtPrefix')}
                            {formatEventDateTime(row.applied_at)}
                          </div>
                        ) : null}
                        {row.registered_at ? (
                          <div>
                            {t('admin.events.attendeesTab.approvedAtPrefix')}
                            {formatEventDateTime(row.registered_at)}
                          </div>
                        ) : (
                          <div>
                            {t('admin.events.attendeesTab.approvedAtPrefix')}
                            {t('common.emptyDash')}
                          </div>
                        )}
                      </td>
                      <td data-label={t('tables.cols.actions')}>
                        <Link
                          to={`/admin/registrations/${row.id}`}
                          className="btn btn-outline btn-sm"
                        >
                          {t('admin.events.attendeesTab.detailBtn')}
                        </Link>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>

          {showSelection && effectiveSelectedIds.length > 0 ? (
            <div
              className="batch-selection-bar"
              role="region"
              aria-label={t('admin.events.attendeesTab.batchBarAria')}
            >
              <div className="batch-selection-summary">
                <strong>
                  {t('admin.events.attendeesTab.batchSelectedBefore')}
                  <span className="tabular-nums">{effectiveSelectedIds.length}</span>
                  {t('admin.events.attendeesTab.batchSelectedAfter')}
                </strong>
                {extraSlotSelectedCount > 0 ? (
                  <span className="text-muted">
                    {t('admin.events.attendeesTab.batchSplitSummary', {
                      general: generalSelectedCount,
                      extra: extraSlotSelectedCount,
                    })}
                  </span>
                ) : null}
              </div>
              <div className="batch-selection-actions">
                <Button
                  size="sm"
                  variant="primary"
                  onClick={() => setBatchDecision('approve')}
                >
                  <Check size={14} aria-hidden="true" />
                  {t('admin.events.attendeesTab.approveSelectedBtn', {
                    count: effectiveSelectedIds.length,
                  })}
                </Button>
                <Button
                  size="sm"
                  variant="destructive"
                  onClick={() => setBatchDecision('reject')}
                >
                  <X size={14} aria-hidden="true" />
                  {t('admin.events.attendeesTab.rejectSelectedBtn', {
                    count: effectiveSelectedIds.length,
                  })}
                </Button>
                <Button size="sm" variant="secondary" onClick={clearSelection}>
                  {t('admin.events.attendeesTab.clearSelectionBtn')}
                </Button>
              </div>
            </div>
          ) : null}

          <Pagination
            meta={attendees.meta}
            onPageChange={(nextPage) => {
              clearSelection();
              onPageChange(nextPage);
            }}
          />
        </>
      )}

      <BatchReviewModal
        open={batchDecision !== null}
        decision={batchDecision ?? 'approve'}
        eventId={event.id}
        eventTitle={event.title}
        registrationIds={effectiveSelectedIds}
        generalSelectedCount={generalSelectedCount}
        extraSlotSelectedCount={extraSlotSelectedCount}
        capacity={attendees?.summary?.capacity ?? event.capacity}
        generalRegisteredCount={
          generalRegisteredCount ??
          attendees?.summary?.general_registered ??
          event.registered_count
        }
        onClose={() => setBatchDecision(null)}
        onSuccess={(res) => {
          void handleBatchSuccess(res);
        }}
        onConflictRefresh={() => {
          void onBatchRefresh?.();
        }}
      />
    </div>
  );
}
