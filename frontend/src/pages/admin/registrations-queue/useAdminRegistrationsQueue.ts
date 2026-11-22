import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import { useSearchParams } from 'react-router-dom';
import { useSafeAuthUser } from '../../../components/admin/useSafeAuthUser';
import { ApiError, apiFetch } from '../../../lib/api';
import { extractFieldErrors, getFriendlyErrorMessage, readErrorNumber } from '../../../lib/errors';
import { countChars, validateReviewNote } from '../../../lib/validation';
import { hasMinSearchTermLength } from '../../../lib/search';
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
} from '../../../types/api';

export const MAX_BATCH_REVIEW = 50;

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

export function useAdminRegistrationsQueue() {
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
        `Approved the attendance application from ${item.applicant.name} for event "${item.event.title}".`,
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
      setActionError(getFriendlyErrorMessage(err));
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
      errs.override_reason = 'Enter a reason for the priority override (1 to 500 characters).';
    }
    const noteErr = validateReviewNote(overrideReviewNote, false);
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
        `Approved ${targetName} with priority override for event "${targetTitle}" (saved to the audit log).`,
      );
      await load();
    } catch (err) {
      const fields = extractFieldErrors(err);
      setOverrideFieldErrors(fields);
      setOverrideFormError(getFriendlyErrorMessage(err));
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
      setGrantError('Enter a reason for allocating the extra slot (1 to 500 characters).');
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
        `Allocated a targeted extra slot for ${applicantName}. The application stays pending review. Select Approve to confirm the seat and issue the ticket.`,
      );
      await load();
    } catch (err) {
      const fields = extractFieldErrors(err);
      setGrantError(fields.grant_reason ?? getFriendlyErrorMessage(err));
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

  const setRowSelected = (id: string, checked: boolean) => {
    if (!checked) {
      setSelectedIds(effectiveSelectedIds.filter((item) => item !== id));
      setSelectionNotice(null);
      return;
    }
    if (effectiveSelectedIds.includes(id)) return;
    if (effectiveSelectedIds.length >= MAX_BATCH_REVIEW) {
      setSelectionNotice(`Each batch review supports at most ${MAX_BATCH_REVIEW} applications.`);
      return;
    }
    setSelectedIds([...effectiveSelectedIds, id]);
    setSelectionNotice(null);
  };

  const setSelectAllVisible = (checked: boolean) => {
    if (!checked || allVisibleSelected) {
      setSelectedIds([]);
      setSelectionNotice(null);
      return;
    }
    const nextIds = selectableRows.slice(0, MAX_BATCH_REVIEW).map((item) => item.id);
    setSelectedIds(nextIds);
    if (selectableRows.length > MAX_BATCH_REVIEW) {
      setSelectionNotice(`Selected up to ${MAX_BATCH_REVIEW} applications for this batch.`);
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
          ? ` (${res.already_target_count} already approved)`
          : '';
      setActionSuccess(
        `Batch approved ${res.approved_count}/${res.processed_count} applications${alreadyNote}.`,
      );
    } else {
      const alreadyNote =
        res.already_target_count > 0
          ? ` (${res.already_target_count} already rejected)`
          : '';
      const promotedNote =
        res.waitlist_promoted_count > 0
          ? `; auto-promoted ${res.waitlist_promoted_count} from waitlist`
          : '';
      setActionSuccess(
        `Batch rejected ${res.rejected_count}/${res.processed_count} applications${alreadyNote}${promotedNote}.`,
      );
    }
    await load();
  };

  return {
    user, eventIdParam, status, lifecycle, queueCategory, stalledOnly, staleHoursValid,
    staleFilterActive, stalePendingCount, showSelection, selectableRows, effectiveSelectedIds,
    selectedEventIds, mixedEvents, singleEventSummary, generalSelectedCount,
    extraSlotSelectedCount, allVisibleSelected, batchDecision, setBatchDecision, selectionNotice,
    clearSelection, setRowSelected, setSelectAllVisible, handleBatchSuccess,
    sort, searchInput,
    setSearchInput, result, loading, loadError, approvingId, actionSuccess, actionError,
    priorityModal, setPriorityModal, overrideReason, setOverrideReason, overrideReviewNote,
    setOverrideReviewNote, overrideFieldErrors, setOverrideFieldErrors, overrideFormError,
    overrideSubmitting, grantTarget, setGrantTarget, grantReason, setGrantReason, grantError,
    setGrantError, grantSubmitting, nowMs, load, updateParam, openPriorityOverrideModal,
    handleQuickApprove, openGrantExtraModal, handlePriorityOverrideSubmit, handleGrantExtraSubmit,
    filteredEventTitle,
  };
}

export type AdminRegistrationsQueueModel = ReturnType<typeof useAdminRegistrationsQueue>;
