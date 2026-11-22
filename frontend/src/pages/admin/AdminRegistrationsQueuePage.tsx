import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import { Link, useSearchParams } from 'react-router-dom';
import { AlertTriangle, Check, Clock, PlusCircle, Search, X } from 'lucide-react';
import { Alert } from '../../components/ui/Alert';
import { ApplicantAttendanceBadge } from '../../components/admin/ApplicantAttendanceBadge';
import { BatchReviewModal } from '../../components/admin/BatchReviewModal';
import { Button } from '../../components/ui/Button';
import { Badge, Card } from '../../components/ui/Card';
import { EmptyState, LoadingState } from '../../components/ui/Feedback';
import { TextareaField } from '../../components/ui/FormFields';
import { Modal } from '../../components/ui/Modal';
import { Pagination } from '../../components/ui/Pagination';
import { useSafeAuthUser } from '../../components/admin/useSafeAuthUser';
import { ApiError, apiFetch } from '../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage, readErrorNumber } from '../../lib/errors';
import {
  approveBlockedReasonLabel,
  computeEffectiveRegistrationStatus,
  formatEventDateTime,
  formatPendingAge,
  getExtraSlotPendingNotice,
  promotionModeLabel,
  queueCategoryLabel,
  registrationStatusBadgeTone,
  registrationStatusLabel,
} from '../../lib/format';
import { countChars, REVIEW_NOTE_MAX, validateReviewNote } from '../../lib/validation';
import { hasMinSearchTermLength } from '../../lib/search';
import { useDocumentTitle } from '../../lib/useDocumentTitle';
import { useI18n } from '../../i18n/I18nContext';
import type {
  AdminRegistrationListResponse,
  AdminRegistrationSort,
  AdminRegistrationView,
  BatchReviewDecision,
  BatchReviewRegistrationsView,
  GrantExtraSlotsResult,
  LifecycleFilter,
  QueueCategoryFilter,
  RegistrationStatus,
} from '../../types/api';

const MAX_BATCH_REVIEW = 50;

const VALID_STATUSES: RegistrationStatus[] = [
  'waitlisted',
  'pending',
  'registered',
  'rejected',
  'cancelled',
];

const VALID_SORTS: AdminRegistrationSort[] = [
  'priority',
  'applied_at',
  '-applied_at',
  'pending_since',
  '-pending_since',
];

function normalizeStatusParam(raw: string | null): RegistrationStatus {
  if (raw && VALID_STATUSES.includes(raw as RegistrationStatus)) {
    return raw as RegistrationStatus;
  }
  return 'pending';
}

function normalizeLifecycleParam(raw: string | null): LifecycleFilter {
  if (raw === 'active' || raw === 'expired') return raw;
  return 'all';
}

function normalizeQueueCategoryParam(raw: string | null): QueueCategoryFilter {
  if (raw === 'direct_pending' || raw === 'promoted_waitlist' || raw === 'targeted_extra') {
    return raw;
  }
  return 'all';
}

function normalizeSortParam(
  raw: string | null,
  status: RegistrationStatus,
): AdminRegistrationSort {
  if (raw && VALID_SORTS.includes(raw as AdminRegistrationSort)) {
    return raw as AdminRegistrationSort;
  }
  return status === 'pending' ? 'priority' : 'applied_at';
}

interface PriorityOverrideModalState {
  item: AdminRegistrationView;
  priorityRank: number | null;
  aheadCount: number | null;
}

export function AdminRegistrationsQueuePage() {
  const { locale, t } = useI18n();
  useDocumentTitle(t('routes.adminRegistrations'));
  const user = useSafeAuthUser();
  const [searchParams, setSearchParams] = useSearchParams();
  const eventIdParam = searchParams.get('event_id') || '';
  const status = normalizeStatusParam(searchParams.get('status'));
  const lifecycle = normalizeLifecycleParam(searchParams.get('lifecycle'));
  const queueCategory = normalizeQueueCategoryParam(searchParams.get('queue_category'));
  const stalledOnly = searchParams.get('stalled') === 'true';
  const rawStaleHours = searchParams.get('stale_hours');
  const parsedStaleHours = rawStaleHours ? Number(rawStaleHours) : null;
  const staleHoursValid =
    parsedStaleHours !== null &&
    Number.isInteger(parsedStaleHours) &&
    parsedStaleHours >= 1 &&
    parsedStaleHours <= 720
      ? parsedStaleHours
      : null;
  const staleFilterActive = status === 'pending' && staleHoursValid !== null;
  const qParam = searchParams.get('q') || '';
  const sort = normalizeSortParam(searchParams.get('sort'), status);
  const page = Math.max(1, Number(searchParams.get('page') || '1') || 1);

  const [searchInput, setSearchInput] = useState(qParam);
  const [syncedQParam, setSyncedQParam] = useState(qParam);
  if (qParam !== syncedQParam) {
    setSyncedQParam(qParam);
    if (searchInput.trim() !== qParam) {
      setSearchInput(qParam);
    }
  }
  const [result, setResult] = useState<AdminRegistrationListResponse | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [approvingId, setApprovingId] = useState<string | null>(null);
  const [actionSuccess, setActionSuccess] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [batchDecision, setBatchDecision] = useState<BatchReviewDecision | null>(null);
  const [selectionNotice, setSelectionNotice] = useState<string | null>(null);

  // Priority Override modal (API-50)
  const [priorityModal, setPriorityModal] = useState<PriorityOverrideModalState | null>(null);
  const [overrideReason, setOverrideReason] = useState('');
  const [overrideReviewNote, setOverrideReviewNote] = useState('');
  const [overrideFieldErrors, setOverrideFieldErrors] = useState<Record<string, string>>({});
  const [overrideFormError, setOverrideFormError] = useState<string | null>(null);
  const [overrideSubmitting, setOverrideSubmitting] = useState(false);

  // Grant Targeted Extra Slot modal (API-86 for pending row)
  const [grantTarget, setGrantTarget] = useState<AdminRegistrationView | null>(null);
  const [grantReason, setGrantReason] = useState('');
  const [grantError, setGrantError] = useState<string | null>(null);
  const [grantSubmitting, setGrantSubmitting] = useState(false);

  const [nowMs, setNowMs] = useState(() => Date.now());
  const reqIdRef = useRef(0);

  useEffect(() => {
    const timer = window.setTimeout(() => {
      const trimmed = searchInput.trim();
      if (trimmed !== qParam) {
        const next = new URLSearchParams(searchParams);
        if (hasMinSearchTermLength(trimmed)) {
          next.set('q', trimmed);
        } else if (trimmed.length === 0) {
          next.delete('q');
        } else {
          return;
        }
        next.set('page', '1');
        setSearchParams(next, { replace: true });
      }
    }, 300);
    return () => window.clearTimeout(timer);
  }, [searchInput, qParam, searchParams, setSearchParams]);

  const load = useCallback(async () => {
    const reqId = ++reqIdRef.current;
    await Promise.resolve();
    if (reqId !== reqIdRef.current) return;
    setLoading(true);
    setLoadError(null);
    try {
      const res = await apiFetch<AdminRegistrationListResponse>(
        '/api/v1/admin/registrations',
        {
          query: {
            ...(eventIdParam ? { event_id: eventIdParam } : {}),
            status,
            ...(lifecycle !== 'all' ? { lifecycle } : {}),
            ...(queueCategory !== 'all' ? { queue_category: queueCategory } : {}),
            ...(stalledOnly ? { stalled: true } : {}),
            ...(staleFilterActive && staleHoursValid !== null
              ? { stale_hours: staleHoursValid }
              : {}),
            ...(hasMinSearchTermLength(qParam) ? { q: qParam.trim() } : {}),
            sort,
            page,
            page_size: 20,
          },
        },
      );
      if (reqId !== reqIdRef.current) return;
      setResult(res);
      setNowMs(Date.now());
    } catch (err) {
      if (reqId !== reqIdRef.current) return;
      setLoadError(getFriendlyErrorMessage(err));
    } finally {
      if (reqId === reqIdRef.current) {
        setLoading(false);
      }
    }
  }, [
    eventIdParam,
    status,
    lifecycle,
    queueCategory,
    stalledOnly,
    staleFilterActive,
    staleHoursValid,
    qParam,
    sort,
    page,
  ]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void load();
    });
    return () => {
      active = false;
    };
  }, [load]);

  const updateParam = (patch: Record<string, string | null>) => {
    setSelectedIds([]);
    setSelectionNotice(null);
    const next = new URLSearchParams(searchParams);
    for (const [key, val] of Object.entries(patch)) {
      if (!val) {
        next.delete(key);
      } else {
        next.set(key, val);
      }
    }
    if (!('page' in patch)) {
      next.set('page', '1');
    }
    setSearchParams(next);
  };

  const openPriorityOverrideModal = (
    item: AdminRegistrationView,
    rankOverride?: number | null,
    aheadOverride?: number | null,
  ) => {
    setPriorityModal({
      item,
      priorityRank: rankOverride ?? item.priority_rank ?? null,
      aheadCount: aheadOverride ?? item.ahead_count ?? null,
    });
    setOverrideReason('');
    setOverrideReviewNote('');
    setOverrideFieldErrors({});
    setOverrideFormError(null);
  };

  const handleQuickApprove = async (item: AdminRegistrationView) => {
    setApprovingId(item.id);
    setActionError(null);
    setActionSuccess(null);
    try {
      await apiFetch<AdminRegistrationView>(
        `/api/v1/admin/registrations/${encodeURIComponent(item.id)}/approve`,
        {
          method: 'POST',
          body: {},
        },
      );
      setActionSuccess(
        t('admin.registrations.queue.quickApproveSuccess', {
          name: item.applicant.name,
          title: item.event.title,
        }),
      );
      await load();
    } catch (err) {
      if (err instanceof ApiError && err.status === 409 && err.code === 'approval_priority_violation') {
        const rank = readErrorNumber(err.errors, 'priority_rank') ?? item.priority_rank ?? null;
        const ahead = readErrorNumber(err.errors, 'ahead_count') ?? item.ahead_count ?? null;
        openPriorityOverrideModal(item, rank, ahead);
        void load();
        return;
      }
      setActionError(getFriendlyErrorMessage(err, locale));
      if (err instanceof ApiError && (err.status === 409 || err.status === 404)) {
        await load();
      }
    } finally {
      setApprovingId(null);
    }
  };

  const handlePriorityOverrideSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!priorityModal) return;
    setOverrideFieldErrors({});
    setOverrideFormError(null);

    const errs: Record<string, string> = {};
    const cleanReason = overrideReason.trim();
    const reasonLen = countChars(cleanReason);
    if (reasonLen < 1 || reasonLen > 500) {
      errs.override_reason = t('admin.registrations.queue.overrideReasonErrExact');
    }
    const noteErr = validateReviewNote(overrideReviewNote, false, locale);
    if (noteErr) {
      errs.review_note = noteErr;
    }

    if (Object.keys(errs).length > 0) {
      setOverrideFieldErrors(errs);
      return;
    }

    const cleanNote = overrideReviewNote.trim();
    setOverrideSubmitting(true);
    try {
      await apiFetch<AdminRegistrationView>(
        `/api/v1/admin/registrations/${encodeURIComponent(priorityModal.item.id)}/approve`,
        {
          method: 'POST',
          body: {
            override_priority: true,
            override_reason: cleanReason,
            ...(cleanNote ? { review_note: cleanNote } : {}),
          },
        },
      );
      const targetName = priorityModal.item.applicant.name;
      const targetTitle = priorityModal.item.event.title;
      setPriorityModal(null);
      setActionSuccess(
        t('admin.registrations.queue.overrideApproveSuccess', {
          name: targetName,
          title: targetTitle,
        }),
      );
      await load();
    } catch (err) {
      const fields = extractFieldErrors(err, locale);
      setOverrideFieldErrors(fields);
      setOverrideFormError(getFriendlyErrorMessage(err, locale));
      if (err instanceof ApiError && err.status === 409) {
        void load();
      }
    } finally {
      setOverrideSubmitting(false);
    }
  };

  const openGrantExtraModal = (item: AdminRegistrationView) => {
    setGrantTarget(item);
    setGrantReason('');
    setGrantError(null);
  };

  const handleGrantExtraSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!grantTarget) return;
    const cleanReason = grantReason.trim();
    const len = countChars(cleanReason);
    if (len < 1 || len > 500) {
      setGrantError(t('admin.registrations.queue.grantReasonErr'));
      return;
    }

    setGrantSubmitting(true);
    setGrantError(null);
    try {
      await apiFetch<GrantExtraSlotsResult>(
        `/api/v1/admin/events/${encodeURIComponent(grantTarget.event.id)}/extra-slots`,
        {
          method: 'POST',
          body: {
            registration_ids: [grantTarget.id],
            grant_reason: cleanReason,
          },
        },
      );
      const applicantName = grantTarget.applicant.name;
      setGrantTarget(null);
      setActionSuccess(
        t('admin.registrations.queue.grantExtraSuccess', { name: applicantName }),
      );
      await load();
    } catch (err) {
      const fields = extractFieldErrors(err, locale);
      setGrantError(fields.grant_reason ?? getFriendlyErrorMessage(err, locale));
      if (err instanceof ApiError && err.status === 409) {
        void load();
      }
    } finally {
      setGrantSubmitting(false);
    }
  };

  const filteredEventTitle = eventIdParam
    ? result?.data.find((item) => item.event.id === eventIdParam)?.event.title
    : undefined;

  const stalePendingCount = result?.stale_pending_count ?? 0;
  const showSelection = status === 'pending';

  const selectableRows = useMemo(
    () =>
      showSelection
        ? (result?.data ?? []).filter(
            (item) =>
              item.status === 'pending' &&
              item.review?.approve_blocked_reason !== 'own_application',
          )
        : [],
    [result?.data, showSelection],
  );

  const selectableById = useMemo(
    () => new Map(selectableRows.map((item) => [item.id, item])),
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
        .filter((item): item is AdminRegistrationView => Boolean(item)),
    [effectiveSelectedIds, selectableById],
  );

  const selectedEventIds = useMemo(
    () => Array.from(new Set(selectedRows.map((item) => item.event.id))),
    [selectedRows],
  );

  const mixedEvents = selectedEventIds.length > 1;
  const singleEventSummary =
    selectedEventIds.length === 1 ? selectedRows[0]?.event ?? null : null;

  const extraSlotSelectedCount = selectedRows.filter(
    (item) =>
      item.capacity_source === 'targeted_extra' ||
      item.queue_category === 'targeted_extra' ||
      item.extra_slot?.effective_status === 'allocated' ||
      item.extra_slot?.status === 'allocated',
  ).length;
  const generalSelectedCount = selectedRows.length - extraSlotSelectedCount;

  const allVisibleSelected =
    selectableRows.length > 0 &&
    selectableRows.every((item) => effectiveSelectedIds.includes(item.id));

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
      setSelectionNotice(
        t('admin.registrations.queue.maxSelectionNotice', { max: MAX_BATCH_REVIEW }),
      );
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
    const nextIds = selectableRows.slice(0, MAX_BATCH_REVIEW).map((item) => item.id);
    setSelectedIds(nextIds);
    if (selectableRows.length > MAX_BATCH_REVIEW) {
      setSelectionNotice(
        t('admin.registrations.queue.cappedSelectionNotice', { max: MAX_BATCH_REVIEW }),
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
          ? t('admin.registrations.queue.batchApprovedAlready', {
              count: res.already_target_count,
            })
          : '';
      setActionSuccess(
        t('admin.registrations.queue.batchApprovedRes', {
          approved: res.approved_count,
          processed: res.processed_count,
          alreadyNote,
        }),
      );
    } else {
      const alreadyNote =
        res.already_target_count > 0
          ? t('admin.registrations.queue.batchRejectedAlready', {
              count: res.already_target_count,
            })
          : '';
      const promotedNote =
        res.waitlist_promoted_count > 0
          ? t('admin.registrations.queue.batchRejectedPromoted', {
              count: res.waitlist_promoted_count,
            })
          : '';
      setActionSuccess(
        t('admin.registrations.queue.batchRejectedRes', {
          rejected: res.rejected_count,
          processed: res.processed_count,
          alreadyNote,
          promotedNote,
        }),
      );
    }
    await load();
  };

  return (
    <div className="flex flex-col gap-6">
      <div className="page-header">
        <div>
          <h1 className="page-title">{t('admin.registrations.queue.headingExact')}</h1>
          <p className="page-subtitle">{t('admin.registrations.queue.subtitleExact')}</p>
        </div>
      </div>

      {stalePendingCount > 0 ? (
        <Alert
          tone="warning"
          title={t('admin.registrations.queue.staleAlertTitle')}
          action={
            !staleFilterActive ? (
              <Button
                size="sm"
                variant="outline"
                onClick={() => updateParam({ status: 'pending', stale_hours: '48' })}
              >
                {t('admin.registrations.queue.staleFilterBtn')}
              </Button>
            ) : undefined
          }
        >
          {t('admin.registrations.queue.staleBannerBefore')}{' '}
          <strong className="tabular-nums">{stalePendingCount}</strong>{' '}
          {t('admin.registrations.queue.staleBannerAfter')}
        </Alert>
      ) : null}

      {actionSuccess ? <Alert tone="success">{actionSuccess}</Alert> : null}
      {actionError ? <Alert tone="destructive">{actionError}</Alert> : null}
      {selectionNotice ? <Alert tone="info">{selectionNotice}</Alert> : null}

      <Card compact>
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex flex-wrap items-center gap-3 flex-1">
            <div className="search-field-wrap">
              <Search size={15} className="search-field-icon" aria-hidden="true" />
              <input
                type="search"
                aria-label={t('admin.registrations.queue.searchAriaExact')}
                className="input input-with-search-icon"
                maxLength={100}
                autoCorrect="off"
                autoCapitalize="none"
                spellCheck={false}
                placeholder={t('admin.registrations.queue.searchPlaceholderExact')}
                value={searchInput}
                onChange={(e) => {
                  clearSelection();
                  setSearchInput(e.target.value);
                }}
              />
            </div>

            <select
              aria-label={t('admin.registrations.queue.statusFilterAria')}
              className="select select-min-170"
              value={status}
              onChange={(e) => {
                const nextStatus = e.target.value as RegistrationStatus;
                updateParam({
                  status: nextStatus,
                  sort: nextStatus === 'pending' ? 'priority' : 'applied_at',
                  ...(nextStatus !== 'pending' ? { stale_hours: null } : {}),
                });
              }}
            >
              <option value="waitlisted">{t('admin.registrations.queue.optWaitlisted')}</option>
              <option value="pending">{t('admin.registrations.queue.optPending')}</option>
              <option value="registered">{t('admin.registrations.queue.optRegistered')}</option>
              <option value="rejected">{t('admin.registrations.queue.optRejected')}</option>
              <option value="cancelled">{t('admin.registrations.queue.optCancelled')}</option>
            </select>

            <select
              aria-label={t('admin.registrations.queue.lifecycleAria')}
              className="select select-min-170"
              value={lifecycle}
              onChange={(e) =>
                updateParam({ lifecycle: e.target.value === 'all' ? null : e.target.value })
              }
            >
              <option value="all">{t('admin.registrations.queue.lifecycleAll')}</option>
              <option value="active">{t('admin.registrations.queue.lifecycleActive')}</option>
              <option value="expired">{t('admin.registrations.queue.lifecycleExpired')}</option>
            </select>

            <select
              aria-label={t('admin.registrations.queue.queueCatAria')}
              className="select select-min-190"
              value={queueCategory}
              onChange={(e) =>
                updateParam({ queue_category: e.target.value === 'all' ? null : e.target.value })
              }
            >
              <option value="all">{t('admin.registrations.queue.queueCatAll')}</option>
              <option value="direct_pending">{t('admin.registrations.queue.queueCatDirect')}</option>
              <option value="promoted_waitlist">{t('admin.registrations.queue.queueCatWaitlist')}</option>
              <option value="targeted_extra">{t('admin.registrations.queue.queueCatExtra')}</option>
            </select>

            <select
              aria-label={t('admin.registrations.queue.sortAria')}
              className="select select-min-200"
              value={sort}
              onChange={(e) => updateParam({ sort: e.target.value })}
            >
              <option value="priority">{t('admin.registrations.queue.sortPriority')}</option>
              <option value="applied_at">{t('admin.registrations.queue.sortAppliedOld')}</option>
              <option value="-applied_at">{t('admin.registrations.queue.sortAppliedNew')}</option>
              <option value="pending_since">{t('admin.registrations.queue.sortPendingOld')}</option>
              <option value="-pending_since">{t('admin.registrations.queue.sortPendingNew')}</option>
            </select>

            <button
              type="button"
              className="btn btn-outline btn-sm filter-toggle-btn"
              aria-pressed={stalledOnly}
              onClick={() => updateParam({ stalled: stalledOnly ? null : 'true' })}
            >
              <AlertTriangle size={14} aria-hidden="true" />
              <span>{t('admin.registrations.queue.stalledChip')}</span>
            </button>

            <button
              type="button"
              className="filter-chip"
              aria-pressed={staleFilterActive && staleHoursValid === 48}
              onClick={() => {
                if (staleFilterActive && staleHoursValid === 48) {
                  updateParam({ stale_hours: null });
                } else {
                  updateParam({ status: 'pending', stale_hours: '48' });
                }
              }}
            >
              <Clock size={14} aria-hidden="true" />
              <span>
                {t('admin.registrations.queue.staleChipPrefix')}
                {stalePendingCount > 0 ? ` (${stalePendingCount})` : ''}
              </span>
            </button>

            {eventIdParam ? (
              <div className="flex items-center gap-2">
                <Badge tone="neutral">
                  {t('admin.registrations.queue.eventChipPrefix')}{' '}
                  {filteredEventTitle || eventIdParam}
                </Badge>
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() => updateParam({ event_id: null })}
                >
                  <X size={13} />
                  <span>{t('admin.registrations.queue.clearEventFilter')}</span>
                </Button>
              </div>
            ) : null}
          </div>

          <span className="text-xs text-muted tabular-nums">
            {result ? t('admin.registrations.queue.countSuffix', { count: result.meta.total_items }) : ''}
          </span>
        </div>
      </Card>

      {loading && !result ? (
        <LoadingState label={t('admin.registrations.queue.loadingExact')} />
      ) : loadError ? (
        <Alert
          tone="destructive"
          title={t('admin.registrations.queue.loadErrorTitle')}
          action={
            <Button size="sm" variant="secondary" onClick={load}>
              {t('common.retry')}
            </Button>
          }
        >
          {loadError}
        </Alert>
      ) : !result || result.data.length === 0 ? (
        <EmptyState
          title={
            status === 'pending'
              ? t('admin.registrations.queue.emptyPendingTitle')
              : t('admin.registrations.queue.emptyOtherTitle')
          }
          description={t('admin.registrations.queue.emptyDescExact')}
        />
      ) : (
        <>
          <div className="table-wrap" tabIndex={0} role="region" aria-label={t('tables.regions.adminRegistrations')}>
            <table className="table table-responsive-cards">
              <thead>
                <tr>
                  {showSelection ? (
                    <th scope="col" className="table-checkbox-col">
                      <input
                        type="checkbox"
                        className="table-checkbox"
                        aria-label={t('admin.registrations.queue.selectAllVisibleAria')}
                        checked={allVisibleSelected}
                        disabled={selectableRows.length === 0}
                        onChange={toggleSelectAllVisible}
                      />
                    </th>
                  ) : null}
                  <th scope="col">{t('tables.cols.applicantPriority')}</th>
                  <th scope="col">{t('tables.cols.eventCapacity')}</th>
                  <th scope="col">{t('tables.cols.reason')}</th>
                  <th scope="col">{t('tables.cols.timeAndAge')}</th>
                  <th scope="col">{t('tables.cols.status')}</th>
                  <th scope="col">{t('tables.cols.actions')}</th>
                </tr>
              </thead>
              <tbody>
                {result.data.map((item) => {
                  const effectiveStatus = computeEffectiveRegistrationStatus(
                    item.status,
                    item.event.status,
                    item.event.starts_at,
                    item.effective_status,
                    nowMs,
                  );
                  const eventStartsMs = new Date(item.event.starts_at).getTime();
                  const isPastOrInactiveEvent =
                    effectiveStatus === 'application_expired' ||
                    effectiveStatus === 'waitlist_expired' ||
                    effectiveStatus === 'event_completed' ||
                    effectiveStatus === 'event_cancelled' ||
                    item.event.status !== 'published' ||
                    (Number.isFinite(eventStartsMs) && eventStartsMs <= nowMs);

                  // Past/started/completed/cancelled events NEVER show stalled warnings
                  const isStalledLive = Boolean(
                    item.is_stalled && item.status === 'pending' && !isPastOrInactiveEvent,
                  );
                  const livePendingAge =
                    !isPastOrInactiveEvent && item.status === 'pending'
                      ? formatPendingAge(item.pending_age_seconds, locale)
                      : null;

                  const resolvedCategory =
                    item.queue_category ??
                    (item.extra_slot || item.capacity_source === 'targeted_extra'
                      ? 'targeted_extra'
                      : item.application?.waitlisted_at
                        ? 'promoted_waitlist'
                        : 'direct_pending');
                  const promoModeText = promotionModeLabel(item.application?.promotion_mode, locale);

                  const blockedMsg = approveBlockedReasonLabel(
                    item.review.approve_blocked_reason,
                    locale,
                  );
                  const rawReason = item.application?.reason?.trim();
                  const reasonChars = rawReason ? Array.from(rawReason) : [];
                  const reasonPreview =
                    reasonChars.length > 100
                      ? `${reasonChars.slice(0, 100).join('')}…`
                      : rawReason;

                  const isPendingRow = item.status === 'pending';
                  const canApproveWithOverride = Boolean(
                    isPendingRow &&
                      !isPastOrInactiveEvent &&
                      !item.review.can_approve &&
                      item.review.can_approve_with_priority_override,
                  );
                  const hasActiveExtraAllocation =
                    item.extra_slot?.effective_status === 'allocated' ||
                    item.extra_slot?.status === 'allocated' ||
                    resolvedCategory === 'targeted_extra';
                  const canGrantExtraRow = Boolean(
                    isPendingRow &&
                      !isPastOrInactiveEvent &&
                      item.applicant.status === 'active' &&
                      user?.id !== item.applicant.id &&
                      !hasActiveExtraAllocation,
                  );

                  const pastRowExplanation = isPendingRow
                    ? effectiveStatus === 'application_expired'
                      ? t('admin.registrations.queue.pastStartedNote')
                      : effectiveStatus === 'event_completed'
                        ? t('admin.registrations.queue.pastCompletedNote')
                        : effectiveStatus === 'event_cancelled'
                          ? t('admin.registrations.queue.pastCancelledNote')
                          : null
                    : null;

                  const isOwnApplication =
                    item.review?.approve_blocked_reason === 'own_application';
                  const isSelected = effectiveSelectedIds.includes(item.id);

                  return (
                    <tr key={item.id}>
                      {showSelection ? (
                        <td data-label={t('tables.cols.select')} className="table-checkbox-col">
                          <input
                            type="checkbox"
                            className="table-checkbox"
                            aria-label={t('admin.registrations.queue.selectRowAria', {
                              name: item.applicant.name,
                            })}
                            checked={isSelected}
                            disabled={!isPendingRow || isOwnApplication}
                            title={
                              isOwnApplication
                                ? t('admin.registrations.queue.ownRowTitle')
                                : undefined
                            }
                            onChange={() => toggleRow(item.id)}
                          />
                        </td>
                      ) : null}
                      <td data-label={t('tables.cols.applicantPriority')}>
                        <div className="font-medium">{item.applicant.name}</div>
                        <div className="text-xs text-muted">{item.applicant.email}</div>
                        <div className="mt-1 pill-balance-row">
                          {!isPastOrInactiveEvent &&
                          isPendingRow &&
                          typeof item.priority_rank === 'number' ? (
                            <Badge tone="ink" className="tabular-nums">
                              {t('admin.registrations.queue.rankBadge', {
                                rank: item.priority_rank,
                              })}
                            </Badge>
                          ) : null}
                          <Badge
                            tone={resolvedCategory === 'targeted_extra' ? 'ink' : 'outline'}
                          >
                            {queueCategoryLabel(resolvedCategory, locale)}
                            {resolvedCategory === 'promoted_waitlist' &&
                            item.application?.original_waitlist_position
                              ? ` (#${item.application.original_waitlist_position})`
                              : ''}
                          </Badge>
                          {resolvedCategory === 'promoted_waitlist' && promoModeText ? (
                            <Badge tone="neutral">{promoModeText}</Badge>
                          ) : null}
                          {item.application?.source_type === 'speaker_fallback' ? (
                            <Badge tone="outline">
                              {t('admin.registrations.queue.speakerFallbackBadge')}
                            </Badge>
                          ) : null}
                          {item.application?.approval_priority_overridden ? (
                            <Badge tone="outline">
                              {t('admin.registrations.queue.priorityOverriddenBadge')}
                            </Badge>
                          ) : null}
                          <ApplicantAttendanceBadge
                            applicantId={item.applicant.id}
                            attendance={item.applicant_attendance}
                          />
                          {item.applicant.status !== 'active' ? (
                            <Badge tone="destructive">
                              {item.applicant.status === 'deactivated'
                                ? t('admin.registrations.queue.accountClosedBadge')
                                : t('admin.registrations.queue.accountSuspendedBadge')}
                            </Badge>
                          ) : null}
                        </div>
                      </td>
                      <td data-label={t('tables.cols.eventCapacity')}>
                        <Link
                          to={`/admin/events/${item.event.id}`}
                          className="font-medium link-underline"
                        >
                          {item.event.title}
                        </Link>
                        <div className="text-xs text-muted tabular-nums mt-1">
                          {t('admin.registrations.queue.seatsDetail', {
                            registered: item.event.registered_count,
                            capacity: item.event.capacity,
                            remaining: item.event.seats_remaining,
                          })}
                          {(item.event.extra_registered_count ?? 0) > 0
                            ? t('admin.registrations.queue.extraSeatsSuffix', {
                                count: item.event.extra_registered_count ?? 0,
                              })
                            : ''}
                        </div>
                      </td>
                      <td data-label={t('tables.cols.reason')} className="text-xs text-muted cell-max-280">
                        {reasonPreview || t('admin.registrations.queue.legacyReasonFallback')}
                      </td>
                      <td data-label={t('tables.cols.timeAndAge')} className="text-xs text-muted tabular-nums">
                        <div>{formatEventDateTime(item.applied_at, locale)}</div>
                        {livePendingAge ? (
                          <div className="mt-1">
                            {t('admin.registrations.queue.pendingAgeRow', { age: livePendingAge })}
                          </div>
                        ) : null}
                        {isStalledLive ? (
                          <div className="mt-1">
                            <Badge tone="destructive">
                              {t('admin.registrations.queue.stalledRowBadge')}
                            </Badge>
                          </div>
                        ) : null}
                      </td>
                      <td data-label={t('tables.cols.status')}>
                        <Badge tone={registrationStatusBadgeTone(effectiveStatus)}>
                          {registrationStatusLabel(effectiveStatus, item.status, locale)}
                        </Badge>
                      </td>
                      <td data-label={t('tables.cols.actions')}>
                        <div className="flex flex-col gap-2 cell-min-150">
                          <div className="flex flex-wrap items-center gap-2">
                            {isPendingRow && item.event.status === 'published' ? (
                              canApproveWithOverride ? (
                                <Button
                                  size="sm"
                                  variant="outline"
                                  disabled={approvingId !== null}
                                  onClick={() => openPriorityOverrideModal(item)}
                                >
                                  {t('admin.registrations.queue.overrideBtn')}
                                </Button>
                              ) : (
                                <Button
                                  size="sm"
                                  variant="primary"
                                  disabled={
                                    !item.review.can_approve ||
                                    isPastOrInactiveEvent ||
                                    approvingId !== null
                                  }
                                  loading={approvingId === item.id}
                                  title={blockedMsg ?? pastRowExplanation ?? undefined}
                                  onClick={() => handleQuickApprove(item)}
                                >
                                  {t('admin.registrations.queue.quickApproveBtn')}
                                </Button>
                              )
                            ) : null}
                            {canGrantExtraRow ? (
                              <Button
                                size="sm"
                                variant="secondary"
                                disabled={approvingId !== null}
                                onClick={() => openGrantExtraModal(item)}
                              >
                                <PlusCircle size={13} aria-hidden="true" />
                                {t('admin.registrations.queue.grantExtraBtn')}
                              </Button>
                            ) : null}
                            <Link
                              to={`/admin/registrations/${item.id}`}
                              className="btn btn-outline btn-sm"
                            >
                              {t('admin.registrations.queue.viewAndProcessBtn')}
                            </Link>
                          </div>
                          {pastRowExplanation ? (
                            <span className="text-xs text-muted">{pastRowExplanation}</span>
                          ) : isPendingRow &&
                            item.event.status === 'published' &&
                            !item.review.can_approve &&
                            blockedMsg ? (
                            <span className="text-xs text-muted">{blockedMsg}</span>
                          ) : null}
                        </div>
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
              aria-label={t('admin.registrations.queue.batchRegionAria')}
            >
              <div className="batch-selection-summary">
                <strong>
                  {t('admin.registrations.queue.batchSelectedBefore')}{' '}
                  <span className="tabular-nums">{effectiveSelectedIds.length}</span>{' '}
                  {t('admin.registrations.queue.batchSelectedAfter')}
                </strong>
                {singleEventSummary ? (
                  <span className="text-muted">
                    {t('admin.registrations.queue.batchEventPrefix')}{' '}
                    <strong>{singleEventSummary.title}</strong>
                  </span>
                ) : null}
                {mixedEvents ? (
                  <span className="text-destructive">
                    {t('admin.registrations.queue.batchMixedError', {
                      count: selectedEventIds.length,
                    })}
                  </span>
                ) : null}
              </div>
              <div className="batch-selection-actions">
                <Button
                  size="sm"
                  variant="primary"
                  disabled={mixedEvents || !singleEventSummary}
                  onClick={() => setBatchDecision('approve')}
                >
                  <Check size={14} aria-hidden="true" />
                  {t('admin.registrations.queue.batchApproveCheckedBtn', {
                    count: effectiveSelectedIds.length,
                  })}
                </Button>
                <Button
                  size="sm"
                  variant="destructive"
                  disabled={mixedEvents || !singleEventSummary}
                  onClick={() => setBatchDecision('reject')}
                >
                  <X size={14} aria-hidden="true" />
                  {t('admin.registrations.queue.batchRejectCheckedBtn', {
                    count: effectiveSelectedIds.length,
                  })}
                </Button>
                <Button size="sm" variant="secondary" onClick={clearSelection}>
                  {t('admin.registrations.queue.clearSelectionBtn')}
                </Button>
              </div>
            </div>
          ) : null}

          <Pagination
            meta={result.meta}
            onPageChange={(nextPage) => updateParam({ page: String(nextPage) })}
          />
        </>
      )}

      {singleEventSummary ? (
        <BatchReviewModal
          open={batchDecision !== null}
          decision={batchDecision ?? 'approve'}
          eventId={singleEventSummary.id}
          eventTitle={singleEventSummary.title}
          registrationIds={effectiveSelectedIds}
          generalSelectedCount={generalSelectedCount}
          extraSlotSelectedCount={extraSlotSelectedCount}
          capacity={singleEventSummary.capacity}
          generalRegisteredCount={
            singleEventSummary.general_registered_count ?? singleEventSummary.registered_count
          }
          onClose={() => setBatchDecision(null)}
          onSuccess={(res) => {
            void handleBatchSuccess(res);
          }}
          onConflictRefresh={() => {
            void load();
          }}
        />
      ) : null}

      <Modal
        open={priorityModal !== null}
        title={t('admin.registrations.queue.overrideModalTitle')}
        onClose={() => !overrideSubmitting && setPriorityModal(null)}
        footer={
          <>
            <Button
              variant="secondary"
              onClick={() => setPriorityModal(null)}
              disabled={overrideSubmitting}
            >
              {t('common.cancel')}
            </Button>
            <Button
              type="submit"
              form="priority-override-queue-form"
              loading={overrideSubmitting}
            >
              {t('admin.registrations.queue.overrideConfirmBtn')}
            </Button>
          </>
        }
      >
        <form
          id="priority-override-queue-form"
          className="form-stack"
          onSubmit={handlePriorityOverrideSubmit}
          noValidate
        >
          {overrideFormError ? <Alert tone="destructive">{overrideFormError}</Alert> : null}
          <Alert tone="warning">
            {t('admin.registrations.queue.overrideAlertBefore')}{' '}
            <strong>{priorityModal?.item.applicant.name}</strong>
            {priorityModal?.priorityRank
              ? t('admin.registrations.queue.overrideAlertRank', {
                  rank: priorityModal.priorityRank,
                })
              : ''}
            {priorityModal?.aheadCount
              ? t('admin.registrations.queue.overrideAlertAhead', {
                  ahead: priorityModal.aheadCount,
                })
              : ''}
            {t('admin.registrations.queue.overrideAlertAfter')}
          </Alert>
          <TextareaField
            id="queue-override-reason"
            label={t('admin.registrations.detail.fifoOverrideLabel')}
            required
            rows={3}
            placeholder={t('admin.registrations.queue.overrideReasonPlaceholder')}
            value={overrideReason}
            onChange={(e) => {
              setOverrideReason(e.target.value);
              if (overrideFieldErrors.override_reason) {
                setOverrideFieldErrors((prev) => ({ ...prev, override_reason: '' }));
              }
            }}
            error={overrideFieldErrors.override_reason || undefined}
            hint={t('admin.registrations.detail.hint500')}
          />
          <TextareaField
            id="queue-override-review-note"
            label={t('admin.registrations.queue.overrideNoteLabel')}
            rows={2}
            value={overrideReviewNote}
            onChange={(e) => {
              setOverrideReviewNote(e.target.value);
              if (overrideFieldErrors.review_note) {
                setOverrideFieldErrors((prev) => ({ ...prev, review_note: '' }));
              }
            }}
            error={overrideFieldErrors.review_note || undefined}
            hint={t('admin.registrations.queue.maxCharsHint', { max: REVIEW_NOTE_MAX })}
          />
        </form>
      </Modal>

      <Modal
        open={grantTarget !== null}
        title={t('admin.registrations.queue.grantModalTitle')}
        onClose={() => !grantSubmitting && setGrantTarget(null)}
        footer={
          <>
            <Button
              variant="secondary"
              onClick={() => setGrantTarget(null)}
              disabled={grantSubmitting}
            >
              {t('common.cancel')}
            </Button>
            <Button
              type="submit"
              form="queue-grant-extra-form"
              loading={grantSubmitting}
            >
              {t('admin.registrations.queue.grantConfirmBtn')}
            </Button>
          </>
        }
      >
        <form
          id="queue-grant-extra-form"
          className="form-stack"
          onSubmit={handleGrantExtraSubmit}
          noValidate
        >
          <Alert tone="info">{getExtraSlotPendingNotice(locale)}</Alert>
          {grantTarget ? (
            <p className="text-sm text-muted m-0">
              {t('admin.registrations.queue.grantTargetApplicant')}{' '}
              <strong>{grantTarget.applicant.name}</strong> ({grantTarget.applicant.email}){' '}
              {t('admin.registrations.queue.grantTargetEvent')}{' '}
              <strong>{grantTarget.event.title}</strong>
            </p>
          ) : null}
          <TextareaField
            id="queue-grant-extra-reason"
            label={t('admin.registrations.queue.grantReasonLabel')}
            required
            rows={3}
            placeholder={t('admin.registrations.queue.grantReasonPlaceholder')}
            value={grantReason}
            onChange={(e) => {
              setGrantReason(e.target.value);
              if (grantError) setGrantError(null);
            }}
            error={grantError ?? undefined}
            hint={t('admin.registrations.queue.grantReasonInternalHint')}
          />
        </form>
      </Modal>
    </div>
  );
}
