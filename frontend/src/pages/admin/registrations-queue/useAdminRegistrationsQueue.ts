import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { useSafeAuthUser } from '../../../components/admin/useSafeAuthUser';
import { ApiError, apiFetch } from '../../../lib/api';
import { getFriendlyErrorMessage } from '../../../lib/errors';
import { hasMinSearchTermLength } from '../../../lib/search';
import type {
  AdminRegistrationListResponse,
  AdminRegistrationView,
  BatchReviewDecision,
  BatchReviewRegistrationsView,
  RegistrationStatus,
} from '../../../types/api';

export const MAX_BATCH_REVIEW = 50;

const VALID_STATUSES: RegistrationStatus[] = ['pending', 'registered', 'rejected', 'revoked', 'cancelled'];
const VALID_SORTS = ['applied_at', '-applied_at', 'links_first'] as const;
const VALID_OCCUPATIONS = ['student', 'working'] as const;
const VALID_BANDS = ['lt_1', '1_3', '3_5', 'gt_5'] as const;
type QueueOccupation = (typeof VALID_OCCUPATIONS)[number];
type QueueBand = (typeof VALID_BANDS)[number];
type QueueSort = (typeof VALID_SORTS)[number];

function readStatus(raw: string | null): RegistrationStatus {
  return raw && VALID_STATUSES.includes(raw as RegistrationStatus) ? (raw as RegistrationStatus) : 'pending';
}

function readOccupation(raw: string | null): QueueOccupation | '' {
  return VALID_OCCUPATIONS.find((value) => value === raw) ?? '';
}

function readBand(raw: string | null): QueueBand | '' {
  return VALID_BANDS.find((value) => value === raw) ?? '';
}

function readHasLinks(raw: string | null): 'true' | 'false' | '' {
  return raw === 'true' || raw === 'false' ? raw : '';
}

function readSort(raw: string | null): QueueSort {
  return raw && VALID_SORTS.includes(raw as QueueSort) ? (raw as QueueSort) : 'applied_at';
}

export function useAdminRegistrationsQueue() {
  const user = useSafeAuthUser();
  const [searchParams, setSearchParams] = useSearchParams();
  const eventIdParam = searchParams.get('event_id') || '';
  const status = readStatus(searchParams.get('status'));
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
  const sort = readSort(searchParams.get('sort'));
  const occupation = readOccupation(searchParams.get('occupation_status'));
  const experienceBand = readBand(searchParams.get('cloud_experience_band'));
  const hasLinks = readHasLinks(searchParams.get('has_links'));
  const page = Math.max(1, Number(searchParams.get('page') || '1') || 1);
  const [searchInput, setSearchInput] = useState(qParam);
  const [syncedQParam, setSyncedQParam] = useState(qParam);
  if (qParam !== syncedQParam) {
    setSyncedQParam(qParam);
    if (searchInput.trim() !== qParam) setSearchInput(qParam);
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
  const [overLimitItem, setOverLimitItem] = useState<AdminRegistrationView | null>(null);
  const [nowMs, setNowMs] = useState(() => Date.now());
  const reqIdRef = useRef(0);

  useEffect(() => {
    const timer = window.setTimeout(() => {
      const trimmed = searchInput.trim();
      if (trimmed === qParam) return;
      const next = new URLSearchParams(searchParams);
      if (hasMinSearchTermLength(trimmed)) next.set('q', trimmed);
      else if (!trimmed) next.delete('q');
      else return;
      next.set('page', '1');
      setSearchParams(next, { replace: true });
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
      const response = await apiFetch<AdminRegistrationListResponse>(
        '/api/v1/admin/registrations',
        {
          query: {
            ...(eventIdParam ? { event_id: eventIdParam } : {}),
            status,
            ...(staleFilterActive && staleHoursValid !== null
              ? { stale_hours: staleHoursValid }
              : {}),
            ...(hasMinSearchTermLength(qParam) ? { q: qParam.trim() } : {}),
            ...(occupation ? { occupation_status: occupation } : {}),
            ...(experienceBand ? { cloud_experience_band: experienceBand } : {}),
            ...(hasLinks ? { has_links: hasLinks } : {}),
            sort,
            page,
            page_size: 20,
          },
        },
      );
      if (reqId !== reqIdRef.current) return;
      setResult(response);
      setNowMs(Date.now());
    } catch (err) {
      if (reqId === reqIdRef.current) setLoadError(getFriendlyErrorMessage(err));
    } finally {
      if (reqId === reqIdRef.current) setLoading(false);
    }
  }, [
    eventIdParam,
    status,
    staleFilterActive,
    staleHoursValid,
    qParam,
    occupation,
    experienceBand,
    hasLinks,
    sort,
    page,
  ]);

  useEffect(() => {
    Promise.resolve().then(() => void load());
    return () => { reqIdRef.current += 1; };
  }, [load]);

  const updateParam = (patch: Record<string, string | null>) => {
    setSelectedIds([]);
    setSelectionNotice(null);
    const next = new URLSearchParams(searchParams);
    for (const [key, value] of Object.entries(patch)) {
      if (value) next.set(key, value);
      else next.delete(key);
    }
    if (!('page' in patch)) next.set('page', '1');
    setSearchParams(next);
  };

  const handleQuickApprove = async (item: AdminRegistrationView, confirmOverLimit = false) => {
    setApprovingId(item.id);
    setActionError(null);
    setActionSuccess(null);
    try {
      await apiFetch<AdminRegistrationView>(`/api/v1/admin/registrations/${encodeURIComponent(item.id)}/approve`, {
        method: 'POST',
        body: { confirm_over_limit: confirmOverLimit },
      });
      setOverLimitItem(null);
      setActionSuccess(`Approved the attendance application from ${item.applicant.name} for event "${item.event.title}".`);
      await load();
    } catch (err) {
      if (err instanceof ApiError && err.status === 409 && err.code === 'confirmation_required') {
        setOverLimitItem(item);
        return;
      }
      setOverLimitItem(null);
      setActionError(getFriendlyErrorMessage(err));
      if (err instanceof ApiError && (err.status === 409 || err.status === 404)) await load();
    } finally {
      setApprovingId(null);
    }
  };

  const filteredEventTitle = eventIdParam
    ? result?.data.find((item) => item.event.id === eventIdParam)?.event.title
    : undefined;

  const stalePendingCount = result?.stale_pending_count ?? 0;
  const showSelection = status === 'pending' || status === 'registered';

  const selectableRows = useMemo(
    () =>
      showSelection
        ? (result?.data ?? []).filter((item) =>
            status === 'registered'
              ? item.status === 'registered' && Boolean(item.review?.can_reject)
              : item.status === 'pending' &&
                item.review?.approve_blocked_reason !== 'own_application',
          )
        : [],
    [result?.data, status, showSelection],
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
      setActionSuccess(
        `Batch rejected ${res.rejected_count}/${res.processed_count} applications${alreadyNote}.`,
      );
    }
    await load();
  };

  return {
    user,
    eventIdParam,
    status,
    staleHoursValid,
    staleFilterActive,
    stalePendingCount,
    showSelection,
    selectableRows,
    effectiveSelectedIds,
    selectedEventIds,
    mixedEvents,
    singleEventSummary,
    allVisibleSelected,
    batchDecision,
    setBatchDecision,
    selectionNotice,
    clearSelection,
    setRowSelected,
    setSelectAllVisible,
    handleBatchSuccess,
    sort,
    occupation,
    experienceBand,
    hasLinks,
    searchInput,
    setSearchInput,
    result,
    loading,
    loadError,
    approvingId,
    overLimitItem,
    setOverLimitItem,
    actionSuccess,
    actionError,
    nowMs,
    load,
    updateParam,
    handleQuickApprove,
    filteredEventTitle,
  };
}

export type AdminRegistrationsQueueModel = ReturnType<typeof useAdminRegistrationsQueue>;
