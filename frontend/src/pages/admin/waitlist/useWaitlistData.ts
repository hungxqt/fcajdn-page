import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { useSafeAuthUser } from '../../../components/admin/useSafeAuthUser';
import { apiFetch } from '../../../lib/api';
import { getFriendlyErrorMessage } from '../../../lib/errors';
import { computeEffectiveRegistrationStatus } from '../../../lib/format';
import { hasMinSearchTermLength } from '../../../lib/search';
import type { LifecycleFilter, ListResponse, WaitlistItemView } from '../../../types/api';

export type WaitlistDialog =
  | { kind: 'override'; item: WaitlistItemView; }
  | { kind: 'reject'; item: WaitlistItemView; }
  | null;

export interface OverCapacityPromptState {
  requestedCount: number;
  candidatePromoteCount: number;
  openGeneralReviewSlots: number;
  overCapacityCount: number;
  baseCapacity: number | null;
  generalRegisteredCount: number | null;
  eligibleGeneralPendingCount: number | null;
}

function normalizeLifecycle(raw: string | null): LifecycleFilter {
  if (raw === 'active' || raw === 'expired') return raw;
  return 'all';
}

export function useWaitlistData() {
  const user = useSafeAuthUser();
  const [searchParams, setSearchParams] = useSearchParams();
  const eventId = searchParams.get('event_id') || '';
  const lifecycle = normalizeLifecycle(searchParams.get('lifecycle'));
  const sourceType = searchParams.get('source_type') || '';
  const applicantStatus = searchParams.get('applicant_status') || '';
  const q = searchParams.get('q') || '';
  const sort = searchParams.get('sort') === '-waitlisted_at' ? '-waitlisted_at' : 'waitlisted_at';
  const page = Math.max(1, Number(searchParams.get('page') || '1') || 1);

  const [result, setResult] = useState<ListResponse<WaitlistItemView> | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [success, setSuccess] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [dialog, setDialog] = useState<WaitlistDialog>(null);
  const [dialogText, setDialogText] = useState('');
  const [dialogError, setDialogError] = useState<string | null>(null);
  const [searchDraft, setSearchDraft] = useState(q);
  const [syncedQ, setSyncedQ] = useState(q);
  if (q !== syncedQ) {
    setSyncedQ(q);
    if (searchDraft.trim() !== q) {
      setSearchDraft(q);
    }
  }
  const [batchCount, setBatchCount] = useState('1');
  const [overCapacityPrompt, setOverCapacityPrompt] = useState<OverCapacityPromptState | null>(
    null,
  );

  // Targeted Extra Slots (API-86) selection & modal state
  const [selectedMap, setSelectedMap] = useState<Map<string, WaitlistItemView>>(() => new Map());
  const [grantTargets, setGrantTargets] = useState<WaitlistItemView[] | null>(null);
  const [grantReason, setGrantReason] = useState('');
  const [grantFifoReason, setGrantFifoReason] = useState('');
  const [forceFifoOverride, setForceFifoOverride] = useState(false);
  const [grantFieldErrors, setGrantFieldErrors] = useState<Record<string, string>>({});
  const [grantFormError, setGrantFormError] = useState<string | null>(null);
  const [grantSubmitting, setGrantSubmitting] = useState(false);

  const [nowMs, setNowMs] = useState(() => Date.now());
  const reqIdRef = useRef(0);

  useEffect(() => {
    const timer = window.setTimeout(() => {
      const trimmed = searchDraft.trim();
      if (trimmed !== q) {
        const next = new URLSearchParams(searchParams);
        if (hasMinSearchTermLength(trimmed)) {
          next.set('q', trimmed);
        } else if (trimmed.length === 0) {
          next.delete('q');
        } else {
          return;
        }
        next.delete('page');
        setSearchParams(next, { replace: true });
      }
    }, 300);
    return () => window.clearTimeout(timer);
  }, [searchDraft, q, searchParams, setSearchParams]);

  const load = useCallback(async () => {
    const reqId = ++reqIdRef.current;
    await Promise.resolve();
    if (reqId !== reqIdRef.current) return;
    setLoading(true);
    setLoadError(null);
    try {
      const res = await apiFetch<ListResponse<WaitlistItemView>>('/api/v1/admin/waitlist', {
        query: {
          ...(eventId ? { event_id: eventId } : {}),
          ...(lifecycle !== 'all' ? { lifecycle } : {}),
          ...(sourceType ? { source_type: sourceType } : {}),
          ...(applicantStatus ? { applicant_status: applicantStatus } : {}),
          ...(hasMinSearchTermLength(q) ? { q: q.trim() } : {}),
          sort,
          page,
          page_size: 20,
        },
      });
      if (reqId === reqIdRef.current) {
        setResult(res);
        setNowMs(Date.now());
        // Prune selected items that are no longer waitlisted or eligible
        setSelectedMap((prev) => {
          if (prev.size === 0) return prev;
          const byId = new Map(res.data.map((row) => [row.id, row]));
          const next = new Map<string, WaitlistItemView>();
          for (const [id, oldItem] of prev.entries()) {
            const refreshed = byId.get(id);
            if (refreshed) {
              if (refreshed.status === 'waitlisted' && refreshed.user.status === 'active') {
                next.set(id, refreshed);
              }
            } else if (!eventId || oldItem.event_id === eventId) {
              next.set(id, oldItem);
            }
          }
          return next;
        });
      }
    } catch (err) {
      if (reqId === reqIdRef.current) setLoadError(getFriendlyErrorMessage(err));
    } finally {
      if (reqId === reqIdRef.current) setLoading(false);
    }
  }, [eventId, lifecycle, sourceType, applicantStatus, q, sort, page]);

  useEffect(() => {
    let active = true;
    Promise.resolve().then(() => {
      if (active) void load();
    });
    return () => {
      active = false;
    };
  }, [load]);

  const setParam = (key: string, value: string) => {
    const next = new URLSearchParams(searchParams);
    if (value) next.set(key, value);
    else next.delete(key);
    if (key !== 'page') next.delete('page');
    if (key === 'event_id' || key === 'lifecycle') {
      setSelectedMap(new Map());
    }
    setSearchParams(next);
  };

  const isRowExpired = useCallback(
    (item: WaitlistItemView): boolean => {
      const effective = computeEffectiveRegistrationStatus(
        item.status,
        item.event_status,
        item.event_starts_at,
        item.effective_status,
        nowMs,
      );
      if (
        effective === 'waitlist_expired' ||
        effective === 'event_completed' ||
        effective === 'event_cancelled' ||
        item.event_status !== 'published'
      ) {
        return true;
      }
      const startsMs = new Date(item.event_starts_at).getTime();
      return Number.isFinite(startsMs) && startsMs <= nowMs;
    },
    [nowMs],
  );

  const isRowSelectableForExtraSlot = useCallback(
    (item: WaitlistItemView): boolean => {
      if (isRowExpired(item)) return false;
      if (user?.id === item.user.id) return false;
      if (item.user.status !== 'active') return false;
      return item.status === 'waitlisted';
    },
    [isRowExpired, user?.id],
  );

  const selectedItems = useMemo(() => Array.from(selectedMap.values()), [selectedMap]);
  const selectedEventId = selectedItems[0]?.event_id ?? null;

  const selectableCurrentPageRows = useMemo(() => {
    if (!result) return [];
    return result.data.filter(
      (item) =>
        isRowSelectableForExtraSlot(item) &&
        (!selectedEventId || item.event_id === selectedEventId),
    );
  }, [result, isRowSelectableForExtraSlot, selectedEventId]);

  const canSelectAllCurrentPage = useMemo(() => {
    if (selectableCurrentPageRows.length === 0) return false;
    const distinctEvents = new Set(selectableCurrentPageRows.map((r) => r.event_id));
    return distinctEvents.size === 1;
  }, [selectableCurrentPageRows]);

  const allSelectableChecked =
    canSelectAllCurrentPage &&
    selectableCurrentPageRows.every((row) => selectedMap.has(row.id));

  const toggleSelectRow = useCallback((item: WaitlistItemView) => {
    if (!isRowSelectableForExtraSlot(item)) return;
    setSelectedMap((prev) => {
      const next = new Map(prev);
      if (next.has(item.id)) {
        next.delete(item.id);
      } else {
        const currentFirst = next.values().next().value as WaitlistItemView | undefined;
        if (currentFirst && currentFirst.event_id !== item.event_id) {
          return prev;
        }
        next.set(item.id, item);
      }
      return next;
    });
  }, [isRowSelectableForExtraSlot]);

  const toggleSelectAllOnPage = useCallback(() => {
    if (!canSelectAllCurrentPage) return;
    setSelectedMap((prev) => {
      const next = new Map(prev);
      if (allSelectableChecked) {
        for (const row of selectableCurrentPageRows) {
          next.delete(row.id);
        }
      } else {
        for (const row of selectableCurrentPageRows) {
          next.set(row.id, row);
        }
      }
      return next;
    });
  }, [allSelectableChecked, canSelectAllCurrentPage, selectableCurrentPageRows]);

  return {
    user, searchParams, eventId, lifecycle, sourceType, applicantStatus, q, sort, page, result, loading,
    loadError, busyId, setBusyId, success, setSuccess, actionError, setActionError, dialog, setDialog,
    dialogText, setDialogText, dialogError, setDialogError, searchDraft, setSearchDraft, batchCount,
    setBatchCount, overCapacityPrompt, setOverCapacityPrompt, selectedMap, setSelectedMap, grantTargets,
    setGrantTargets, grantReason, setGrantReason, grantFifoReason, setGrantFifoReason, forceFifoOverride,
    setForceFifoOverride, grantFieldErrors, setGrantFieldErrors, grantFormError, setGrantFormError,
    grantSubmitting, setGrantSubmitting, nowMs, load, setParam, isRowExpired,
    isRowSelectableForExtraSlot, selectedItems, selectedEventId, selectableCurrentPageRows, canSelectAllCurrentPage,
    allSelectableChecked, toggleSelectRow, toggleSelectAllOnPage,
  };
}

export type WaitlistData = ReturnType<typeof useWaitlistData>;
