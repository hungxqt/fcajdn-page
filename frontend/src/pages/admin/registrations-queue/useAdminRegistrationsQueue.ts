import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useLocation, useNavigationType, useSearchParams } from 'react-router-dom';
import { useSafeAuthUser } from '../../../components/admin/useSafeAuthUser';
import { useEventStreamSubscriptions } from '../../../hooks/useEventStream';
import { useRefreshCoordinator } from '../../../hooks/useRefreshCoordinator';
import { apiFetch } from '../../../lib/api';
import { getFriendlyErrorMessage } from '../../../lib/errors';
import { hasMinSearchTermLength } from '../../../lib/search';
import type {
  AdminRegistrationListResponse,
  AdminRegistrationView,
  AdminEventSummaryView,
  BatchReviewDecision,
  BatchReviewRegistrationsView,
  ListResponse,
  RegistrationStatus,
} from '../../../types/api';

import { takeQueuePosition } from './queueNavigation';

export const MAX_BATCH_REVIEW = 50;

type QueueStatus = RegistrationStatus | 'all';
const VALID_STATUSES: QueueStatus[] = ['all', 'pending', 'registered', 'rejected', 'revoked', 'cancelled'];
const VALID_SORTS = ['applied_at', '-applied_at', 'links_first'] as const;
const VALID_OCCUPATIONS = ['student', 'working'] as const;
const VALID_BANDS = ['lt_1', '1_3', '3_5', 'gt_5'] as const;
type QueueOccupation = (typeof VALID_OCCUPATIONS)[number];
type QueueBand = (typeof VALID_BANDS)[number];
type QueueSort = (typeof VALID_SORTS)[number];

type QueueEvent = Pick<AdminEventSummaryView, 'id' | 'title' | 'capacity' | 'registered_count'>;

function readStatus(raw: string | null): QueueStatus {
  return VALID_STATUSES.find((status) => status === raw) ?? 'pending';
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
  const { key, search, state } = useLocation();
  const navigationType = useNavigationType();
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
  const [actionSuccess, setActionSuccess] = useState<string | null>(null);
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [batchSession, setBatchSession] = useState<{
    decision: BatchReviewDecision;
    event: QueueEvent;
  } | null>(null);
  const [selectionNotice, setSelectionNotice] = useState<string | null>(null);
  const [nowMs, setNowMs] = useState(() => Date.now());
  const coordinator = useRefreshCoordinator();
  const queueQueryKey = JSON.stringify([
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
  const activeQueueKeyRef = useRef(queueQueryKey);
  useEffect(() => {
    activeQueueKeyRef.current = queueQueryKey;
  }, [queueQueryKey]);
  const resultRef = useRef(result);
  useEffect(() => {
    resultRef.current = result;
  }, [result]);
  const [eventOptions, setEventOptions] = useState<QueueEvent[]>([]);
  const [eventOptionsFailed, setEventOptionsFailed] = useState(false);
  const [eventDetail, setEventDetail] = useState<QueueEvent | null>(null);
  const queueReady = result !== null || loadError !== null;

  useEffect(() => {
    if (!queueReady) return;
    const controller = new AbortController();
    const now = new Date().toISOString();
    const lists = [
      { from: now, sort: 'starts_at' },
      { to: now, sort: '-starts_at' },
    ];
    void Promise.allSettled(lists.map((query) =>
      apiFetch<ListResponse<AdminEventSummaryView>>('/api/v1/admin/events', {
        query: { ...query, page_size: 25 }, signal: controller.signal,
      }),
    )).then((responses) => {
      if (controller.signal.aborted) return;
      const events = responses.flatMap((response) => {
        if (response.status !== 'fulfilled') return [];
        return response.value.data ?? [];
      });
      setEventOptions([...new Map(events.map((event) => [event.id, event])).values()]);
      setEventOptionsFailed(responses.some((response) => response.status === 'rejected'));
    });
    return () => controller.abort();
  }, [queueReady]);

  const selectedQueueEvent = result?.data.find((item) => item.event.id === eventIdParam)?.event;
  const selectedOption = eventOptions.find((event) => event.id === eventIdParam);
  const selectedEvent = selectedQueueEvent ?? selectedOption ?? (eventDetail?.id === eventIdParam ? eventDetail : null);
  const hasSelectedEvent = Boolean(selectedEvent);
  useEffect(() => {
    if (!eventIdParam || !queueReady || hasSelectedEvent) return;
    const controller = new AbortController();
    void apiFetch<QueueEvent>(`/api/v1/admin/events/${encodeURIComponent(eventIdParam)}`, {
      signal: controller.signal,
    }).then((event) => {
      if (!controller.signal.aborted) setEventDetail(event);
    }).catch(() => {
      // A stale or inaccessible event ID can still be cleared via the picker.
    });
    return () => controller.abort();
  }, [eventIdParam, queueReady, hasSelectedEvent]);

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

  const buildQueueQuery = useCallback(
    () => ({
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
    }),
    [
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
    ],
  );

  const load = useCallback(async () => {
    const targetQueryKey = queueQueryKey;
    const query = buildQueueQuery();
    const handle = coordinator.beginNormal();
    await Promise.resolve();
    if (!handle.isCurrent() || activeQueueKeyRef.current !== targetQueryKey) {
      handle.finish();
      return;
    }
    setLoading(true);
    setLoadError(null);
    let redirected = false;
    try {
      const response = await apiFetch<AdminRegistrationListResponse>(
        '/api/v1/admin/registrations',
        { query, signal: handle.signal },
      );
      if (!handle.isCurrent() || activeQueueKeyRef.current !== targetQueryKey) return;
      const { total_items, total_pages } = response.meta;
      if (!response.data.length && total_items > 0 && total_pages > 0 && page > total_pages) {
        const position = takeQueuePosition(key, search, state, navigationType === 'POP');
        const next = new URLSearchParams(search);
        next.set('page', String(total_pages));
        setSearchParams(next, {
          replace: true,
          state: { queue: { search: next.toString(), id: '', index: Number.MAX_SAFE_INTEGER, scrollY: position?.scrollY ?? 0 } },
        });
        redirected = true;
        return;
      }
      setResult(response);
      setNowMs(Date.now());
    } catch (err) {
      if (!(err instanceof DOMException && err.name === 'AbortError') && handle.isCurrent()) {
        setLoadError(getFriendlyErrorMessage(err));
      }
    } finally {
      const shouldClear = !redirected && handle.isLatestNormal();
      handle.finish();
      if (shouldClear) setLoading(false);
    }
  }, [
    buildQueueQuery,
    coordinator,
    key,
    navigationType,
    page,
    queueQueryKey,
    search,
    setLoadError,
    setLoading,
    setNowMs,
    setResult,
    setSearchParams,
    state,
  ]);

  useEffect(() => {
    Promise.resolve().then(() => void load());
  }, [load]);

  const reloadSilent = async () => {
    if (!resultRef.current) {
      await load();
      return;
    }
    const targetQueryKey = queueQueryKey;
    const query = buildQueueQuery();
    const scopedEventId = eventIdParam;
    coordinator.requestSilent(async (handle) => {
      try {
        const response = await apiFetch<AdminRegistrationListResponse>(
          '/api/v1/admin/registrations',
          { query, signal: handle.signal },
        );
        if (!handle.isCurrent() || activeQueueKeyRef.current !== targetQueryKey) return;
        setResult(response);
        setNowMs(Date.now());
        setLoadError(null);
        if (scopedEventId && !response.data.some((item) => item.event.id === scopedEventId)) {
          apiFetch<QueueEvent>(`/api/v1/admin/events/${encodeURIComponent(scopedEventId)}`, {
            signal: handle.signal,
          })
            .then((event) => {
              if (handle.isCurrent()) setEventDetail(event);
            })
            .catch(() => {
              // Ignore non-blocking event header refresh error.
            });
        }
      } catch (err) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        // Non-blocking background sync preserves filters, pagination, and bulk selection.
      }
    });
  };

  useEventStreamSubscriptions({
    subscriptions: eventIdParam
      ? [
          { module: 'realtime.review_queue', topics: [`event:${eventIdParam}:registrations`] },
          { module: 'realtime.event_details', topics: [`event:${eventIdParam}:detail`] },
          { module: 'realtime.checkin', topics: [`event:${eventIdParam}:checkins`] },
        ]
      : [
          { module: 'realtime.review_queue', topics: ['admin:registrations'] },
          { module: 'realtime.checkin', topics: [], prefixTopics: ['event:'] },
        ],
    onEvent: () => void reloadSilent(),
    onResync: () => void reloadSilent(),
  });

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

  const stalePendingCount = result?.stale_pending_count ?? 0;
  const showSelection = status === 'all' || status === 'pending' || status === 'registered';

  const selectableRows = useMemo(
    () =>
      showSelection
        ? (result?.data ?? []).filter((item) => {
            if (status === 'registered') return item.status === 'registered' && item.review.can_reject;
            return item.status === 'pending' && (item.review.can_approve || item.review.can_reject);
          })
        : [],
    [result?.data, status, showSelection],
  );

  const selectableById = useMemo(
    () => new Map(selectableRows.map((item) => [item.id, item])),
    [selectableRows],
  );

  const canSelectRow = useCallback((item: AdminRegistrationView) => selectableById.has(item.id), [selectableById]);

  const effectiveSelectedIds = useMemo(
    () => (showSelection ? selectedIds.filter((id) => selectableById.has(id)) : []),
    [selectedIds, selectableById, showSelection],
  );

  const [prevResult, setPrevResult] = useState(result);
  if (result !== prevResult) {
    setPrevResult(result);
    if (selectedIds.length > 0) {
      const prunedCount = selectedIds.length - effectiveSelectedIds.length;
      if (prunedCount > 0) {
        setSelectedIds(effectiveSelectedIds);
        if (batchSession === null) {
          setSelectionNotice(
            prunedCount === 1
              ? '1 selected application is no longer eligible and was removed from your selection.'
              : `${prunedCount} selected applications are no longer eligible and were removed from your selection.`,
          );
        }
      }
    }
  }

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
  const batchDecision = batchSession?.decision ?? null;
  const setBatchDecision = (next: BatchReviewDecision | null) => {
    if (next === null) {
      setBatchSession(null);
      return;
    }
    if (!singleEventSummary || effectiveSelectedIds.length === 0) return;
    setBatchSession({ decision: next, event: singleEventSummary });
  };
  const liveBatchEvent = batchSession
    ? (result?.data.find((item) => item.event.id === batchSession.event.id)?.event ??
      (selectedEvent?.id === batchSession.event.id ? selectedEvent : null) ??
      batchSession.event)
    : null;
  const canBatchApprove =
    singleEventSummary !== null && selectedRows.every((item) => item.review.can_approve);
  const canBatchReject =
    singleEventSummary !== null && selectedRows.every((item) => item.review.can_reject);

  const allVisibleSelected =
    selectableRows.length > 0 &&
    selectableRows.every((item) => effectiveSelectedIds.includes(item.id));

  const clearSelection = () => {
    setSelectedIds([]);
    setSelectionNotice(null);
  };

  const setRowSelected = (id: string, checked: boolean) => {
    if (!checked) {
      setSelectedIds((prev) => prev.filter((item) => item !== id && selectableById.has(item)));
      setSelectionNotice(null);
      return;
    }
    if (!selectableById.has(id)) return;
    if (effectiveSelectedIds.length >= MAX_BATCH_REVIEW) {
      setSelectionNotice(`Each batch review supports at most ${MAX_BATCH_REVIEW} applications.`);
      return;
    }
    setSelectionNotice(null);
    setSelectedIds((prev) => {
      const filtered = prev.filter((item) => selectableById.has(item));
      if (filtered.includes(id)) return filtered;
      if (filtered.length >= MAX_BATCH_REVIEW) {
        return filtered;
      }
      return [...filtered, id];
    });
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
    setBatchSession(null);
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
    await coordinator.runMutation(async () => {
      await load();
    });
  };

  return {
    user,
    eventIdParam,
    status,
    staleHoursValid,
    staleFilterActive,
    stalePendingCount,
    showSelection,
    canSelectRow,
    effectiveSelectedIds,
    selectedEventIds,
    mixedEvents,
    singleEventSummary,
    batchSession,
    liveBatchEvent,
    canBatchApprove,
    canBatchReject,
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
    actionSuccess,
    nowMs,
    load,
    updateParam,
    eventOptions,
    eventOptionsFailed,
    selectedEvent,
  };
}

export type AdminRegistrationsQueueModel = ReturnType<typeof useAdminRegistrationsQueue>;
