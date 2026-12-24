import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { useSafeAuthUser } from '../../../components/admin/useSafeAuthUser';
import { useEventStream } from '../../../hooks/useEventStream';
import {
  ApiError,
  apiFetch,
  getEventCheckInPack,
  renewCurrentSession,
} from '../../../lib/api';
import { getCheckInErrorMessage, getFriendlyErrorMessage, isUncertainCheckInError } from '../../../lib/errors';
import {
  deleteOfflinePack,
  getOwnPendingSummary,
  listOwnQuarantined,
  loadOfflinePack,
  saveOfflinePack,
  subscribeOfflineCheckIns,
  verifyOfflineCredential,
  type OfflinePackSummary,
} from '../../../lib/offlineCheckInStore';
import { runLegacyMoveWithFreshBootstrap } from '../../../lib/offlineLegacyMove';
import { offlineNow } from '../../../lib/offlineClock';
import { getOwnSessionEndsAt, noteOwnerSessionExpiry } from '../../../lib/offlineSession';
import { syncOwnPendingCheckIns, type OfflineSyncError } from '../../../lib/offlineSync';
import { computeCheckInWindowBounds, normalizeTicketIdInput } from '../../../lib/tickets';
import type {
  AdminEventSummaryView,
  CheckInCredential,
  CheckInHistoryResponse,
  CheckInResponse,
  EventStatus,
  EventSummaryView,
  EventView,
  ListResponse,
  StaffEventSummaryView,
  SyncCheckInsResponse,
  ViewerParticipationType,
} from '../../../types/api';
import type { CheckInSubmissionOutcome } from '../../../components/check-in/CheckInResult';

import { describeEventAdmissionAvailability } from './checkInAvailability';
import { useExpressFeedback } from './useExpressFeedback';

export type CheckInEventOption = AdminEventSummaryView | StaffEventSummaryView;

const SCAN_MODE_KEY = 'admin-check-in-scan-mode';
type ScanMode = 'standard' | 'express';
/** `sliding_renewal_threshold_seconds`: "Extend session" shows within this of the session's end. */
const SESSION_RENEWAL_WINDOW_MS = 6 * 60 * 60 * 1000;

/** What the owner sees after a sync that did not get through (ADR-multi-account 3.10.5, A1). */
function offlineSyncErrorMessage(error: OfflineSyncError, eventTitle: string | null, remaining: number): string {
  const records = `${remaining} ${remaining === 1 ? 'check-in' : 'check-ins'}`;
  switch (error.kind) {
    case 'access_lost':
      return `You no longer have check-in access to ${eventTitle ?? 'this event'}; ${records} cannot be synced.`;
    case 'window_closed':
      return 'The sync window for this event has closed, so its check-ins recorded offline can no longer be synced.';
    case 'transition':
      return 'This browser changed account. Sign in again as yourself to sync these check-ins.';
    case 'offline':
      return 'Syncing needs a connection. The check-ins stay on this device.';
    case 'transient':
      return `${error.message} The check-ins stay on this device and sync again automatically.`;
    default:
      return error.message;
  }
}

function readScanMode(): ScanMode {
  try {
    return localStorage.getItem(SCAN_MODE_KEY) === 'express' ? 'express' : 'standard';
  } catch {
    return 'standard';
  }
}

export function useAdminCheckIn() {
  const authUser = useSafeAuthUser();
  const isGlobalAdmin = !authUser || authUser.role === 'admin';
  const [searchParams, setSearchParams] = useSearchParams();
  const setSearchParamsRef = useRef(setSearchParams);
  const selectedEventId =
    searchParams.get('event_id')?.trim() || searchParams.get('event')?.trim() || '';

  // Event chooser state
  const [chooserOpenedFor, setChooserOpenedFor] = useState<string | null>(null);
  const chooserOpen = !selectedEventId || chooserOpenedFor === selectedEventId;
  const setChooserOpen = (open: boolean) => setChooserOpenedFor(open ? selectedEventId : null);
  const [searchInput, setSearchInput] = useState('');
  const [debouncedQuery, setDebouncedQuery] = useState('');
  const [statusFilter, setStatusFilter] = useState<EventStatus | 'all'>('all');
  const [eventsPage, setEventsPage] = useState(1);
  const [eventsAttempt, setEventsAttempt] = useState(0);
  const trimmedSearch = searchInput.trim();
  const searchQuery = trimmedSearch.length >= 2 ? trimmedSearch : '';
  const searchPending = searchQuery !== debouncedQuery;
  const eventsFilter = useMemo(() => ({
    path: isGlobalAdmin ? '/api/v1/admin/events' : '/api/v1/me/staff-events',
    status: statusFilter === 'all' || (!isGlobalAdmin && statusFilter === 'draft') ? undefined : statusFilter,
    q: debouncedQuery || undefined,
  }), [debouncedQuery, isGlobalAdmin, statusFilter]);
  const eventsRequest = useMemo(() => ({
    filter: eventsFilter, page: eventsPage, attempt: eventsAttempt,
  }), [eventsAttempt, eventsFilter, eventsPage]);
  const [lastEventsPage, setLastEventsPage] = useState<{
    request: typeof eventsRequest;
    result: ListResponse<CheckInEventOption>;
  } | null>(null);
  const [eventsFailure, setEventsFailure] = useState<{
    request: typeof eventsRequest;
    message: string;
  } | null>(null);

  const eventsResult = !searchPending && lastEventsPage?.request === eventsRequest ? lastEventsPage.result : null;
  const eventsError = !searchPending && eventsFailure?.request === eventsRequest ? eventsFailure.message : null;
  const eventsLoading = !eventsResult && eventsError === null;
  // Keep both pagers available with the last confirmed metadata for these filters.
  const eventsPageMeta = !searchPending && lastEventsPage?.request.filter === eventsFilter
    ? lastEventsPage.result.meta
    : null;
  const retryEvents = () => setEventsAttempt((attempt) => attempt + 1);

  // Selected event details
  const [selectedEvent, setSelectedEvent] = useState<EventSummaryView | StaffEventSummaryView | null>(null);
  const [selectedEventLoading, setSelectedEventLoading] = useState(false);
  const [selectedEventError, setSelectedEventError] = useState<string | null>(null);

  // Offline check-in pack & sync state (Finding 30)
  const [browserOffline, setBrowserOffline] = useState<boolean>(() =>
    typeof navigator !== 'undefined' ? !navigator.onLine : false,
  );
  const [apiUnavailable, setApiUnavailable] = useState(false);
  const [offlinePackSummary, setOfflinePackSummary] = useState<OfflinePackSummary | null>(null);
  // The active owner's own pending check-ins of this event, never another account's (R2).
  const [pendingCount, setPendingCount] = useState(0);
  const [pendingDeadline, setPendingDeadline] = useState<string | null>(null);
  const [quarantinedCount, setQuarantinedCount] = useState(0);
  const [sessionEndsAt, setSessionEndsAt] = useState<number | null>(null);
  const [sessionEndsSoon, setSessionEndsSoon] = useState(false);
  const [renewingSession, setRenewingSession] = useState(false);
  const [renewError, setRenewError] = useState<string | null>(null);
  const [downloadingPack, setDownloadingPack] = useState(false);
  const [packError, setPackError] = useState<string | null>(null);
  const [syncingOutbox, setSyncingOutbox] = useState(false);
  const [syncError, setSyncError] = useState<string | null>(null);
  const [lastSyncReport, setLastSyncReport] = useState<SyncCheckInsResponse | null>(null);

  // Manual ticket input & submission state
  const [manualInput, setManualInput] = useState('');
  const [manualFieldError, setManualFieldError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const [outcomesByEvent, setOutcomesByEvent] = useState<
    Record<string, CheckInSubmissionOutcome>
  >({});
  const [scanMode, setScanModeState] = useState<ScanMode>(readScanMode);
  const [feedbackEnabled, setFeedbackEnabled] = useState(true);
  const { primeAudio, playFeedback } = useExpressFeedback(scanMode === 'express' && feedbackEnabled);
  const setScanMode = (mode: ScanMode) => {
    setScanModeState(mode);
    try {
      localStorage.setItem(SCAN_MODE_KEY, mode);
    } catch {
      // Scanning still works when browser storage is unavailable.
    }
  };
  const [manualOpen, setManualOpen] = useState(false);
  const [scannerRestartToken, setScannerRestartToken] = useState(0);
  const [sessionLog, setSessionLog] = useState<CheckInResponse[]>([]);

  // History state for currently selected event
  const [historyRoleFilter, setHistoryRoleFilter] = useState<'all' | ViewerParticipationType>(
    'all',
  );
  const [historyPage, setHistoryPage] = useState(1);
  const [progressRevision, setProgressRevision] = useState(0);
  const [history, setHistory] = useState<CheckInHistoryResponse | null>(null);
  const [historyLoading, setHistoryLoading] = useState(false);
  const [historyError, setHistoryError] = useState<string | null>(null);

  const inFlightRef = useRef(false);
  const syncInFlightRef = useRef(false);
  const offlineWriteRef = useRef(Promise.resolve());
  const writeOffline = useCallback(<T,>(write: () => Promise<T>): Promise<T> => {
    const pending = offlineWriteRef.current.then(write);
    offlineWriteRef.current = pending.then(() => undefined, () => undefined);
    return pending;
  }, []);
  const autoSelectPendingRef = useRef(!searchParams.has('event_id') && !searchParams.has('event'));
  const searchInputRef = useRef(searchInput);
  const eventsRequestRef = useRef(eventsRequest);
  const mountedRef = useRef(true);
  const selectedEventIdRef = useRef(selectedEventId);
  useLayoutEffect(() => {
    setSearchParamsRef.current = setSearchParams;
    searchInputRef.current = searchInput;
    eventsRequestRef.current = eventsRequest;
    selectedEventIdRef.current = selectedEventId;
  }, [eventsRequest, searchInput, selectedEventId, setSearchParams]);

  const manualInputRef = useRef<HTMLInputElement | null>(null);
  const historyAbortRef = useRef<AbortController | null>(null);
  const historyReqSeqRef = useRef(0);
  const loadedHistoryScope = useRef<string | null>(null);
  const historyRefreshPending = useRef(false);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      historyAbortRef.current?.abort();
    };
  }, []);

  // Reset pagination only when the applied search query changes.
  useEffect(() => {
    if (!searchPending) return;

    const timer = window.setTimeout(() => {
      setDebouncedQuery(searchQuery);
      setEventsPage(1);
    }, 250);
    return () => window.clearTimeout(timer);
  }, [searchPending, searchQuery]);

  // Load event list (global admins see all events; scoped staff see assigned events via API-121)
  useEffect(() => {
    const controller = new AbortController();
    const { filter, page: requestedPage } = eventsRequest;
    const isCurrentRequest = () => !controller.signal.aborted && eventsRequestRef.current === eventsRequest;
    const requestPage = (page: number, forAutoSelect = false) =>
      apiFetch<ListResponse<CheckInEventOption>>(
        filter.path,
        {
          query: {
            status: filter.status,
            sort: 'check_in_priority',
            q: filter.q,
            page,
            page_size: 20,
          },
          signal: controller.signal,
          maxAttempts: forAutoSelect ? 1 : undefined,
        },
      );

    const canAutoSelect = () => !selectedEventIdRef.current && !searchInputRef.current &&
      !filter.q && !filter.status && requestedPage === 1 && isCurrentRequest();

    queueMicrotask(() => {
      if (isCurrentRequest()) void loadEvents();
    });

    async function loadEvents() {
      let result: ListResponse<CheckInEventOption>;
      try {
        result = await requestPage(requestedPage);
        if (!isCurrentRequest()) return;
        setLastEventsPage({ request: eventsRequest, result });
      } catch (err) {
        if (isCurrentRequest()) {
          setEventsFailure({ request: eventsRequest, message: getFriendlyErrorMessage(err) });
        }
        return;
      }

      if (!autoSelectPendingRef.current || !canAutoSelect()) return;
      autoSelectPendingRef.current = false;

      const { total_pages: totalPages, total_items: totalItems } = result.meta;
      if (result.meta.page !== 1 || totalPages > 2) return;

      const openEvents = (events: CheckInEventOption[]) => {
        const now = Date.now();
        return events.filter((event) => {
          if (event.status !== 'published') return false;
          const { opensAtIso, closesAtIso } = computeCheckInWindowBounds(event.starts_at, event.ends_at);
          return opensAtIso && closesAtIso && Date.parse(opensAtIso) <= now && now < Date.parse(closesAtIso);
        });
      };
      let allEvents = result.data;
      if (totalPages === 2) {
        if (openEvents(result.data).length > 1) return;
        const next = await requestPage(2, true).catch(() => null);
        if (!next || !canAutoSelect() || next.meta.page !== 2 ||
            next.meta.total_pages !== totalPages || next.meta.total_items !== totalItems) return;
        allEvents = [...allEvents, ...next.data];
      }

      // Check coverage across pages before trusting the result of auto-selection.
      if (allEvents.length !== totalItems ||
          new Set(allEvents.map((event) => event.id)).size !== totalItems) return;
      const candidates = openEvents(allEvents);
      if (candidates.length !== 1) return;
      const [candidate] = candidates;
      setSearchParamsRef.current((params) => {
        const next = new URLSearchParams(params);
        if (!next.has('event_id') && !next.has('event')) next.set('event_id', candidate.id);
        return next;
      }, { replace: true });
    }

    return () => controller.abort();
  }, [eventsRequest]);

  const lastEventsResult = lastEventsPage?.result;
  // Load selected event details (cancels stale read on event change)
  useEffect(() => {
    const controller = new AbortController();
    queueMicrotask(() => {
      if (controller.signal.aborted) return;
      if (!selectedEventId) {
        setSelectedEvent(null);
        setSelectedEventError(null);
        setSelectedEventLoading(false);
        return;
      }

      const fromList = lastEventsResult?.data.find((ev) => ev.id === selectedEventId) ?? null;
      if (fromList) {
        setSelectedEvent(fromList);
      }

      setSelectedEventLoading(!fromList);
      setSelectedEventError(null);

      apiFetch<EventView>(`/api/v1/events/${encodeURIComponent(selectedEventId)}`, {
        signal: controller.signal,
      })
        .then((ev) => {
          if (controller.signal.aborted || selectedEventIdRef.current !== selectedEventId) return;
          setSelectedEvent(ev);
        })
        .catch((err) => {
          if (err instanceof DOMException && err.name === 'AbortError') return;
          if (controller.signal.aborted || selectedEventIdRef.current !== selectedEventId) return;
          if (!fromList) {
            setSelectedEvent(null);
            setSelectedEventError(getFriendlyErrorMessage(err));
          }
        })
        .finally(() => {
          if (!controller.signal.aborted && selectedEventIdRef.current === selectedEventId) {
            setSelectedEventLoading(false);
          }
        });
    });
    return () => controller.abort();
  }, [lastEventsResult, selectedEventId]);

  const fetchHistory = useCallback(
    async (
      targetEventId: string,
      pageArg: number,
      roleArg: 'all' | ViewerParticipationType,
      silent = false,
    ) => {
      if (!targetEventId) {
        historyAbortRef.current?.abort();
        historyAbortRef.current = null;
        loadedHistoryScope.current = null;
        historyRefreshPending.current = false;
        setHistory(null);
        setHistoryError(null);
        setHistoryLoading(false);
        return;
      }

      historyAbortRef.current?.abort();
      const controller = new AbortController();
      historyAbortRef.current = controller;
      const seq = ++historyReqSeqRef.current;
      const scope = JSON.stringify([targetEventId, pageArg, roleArg]);
      const skipSpinner = silent && loadedHistoryScope.current === scope && !historyRefreshPending.current;
      historyRefreshPending.current = !skipSpinner;

      if (!skipSpinner) {
        setHistoryLoading(true);
        setHistoryError(null);
      }

      try {
        const res = await apiFetch<CheckInHistoryResponse>(
          `/api/v1/admin/events/${encodeURIComponent(targetEventId)}/check-ins`,
          {
            query: {
              page: pageArg,
              page_size: 20,
              type: roleArg === 'all' ? undefined : roleArg,
            },
            signal: controller.signal,
          },
        );
        if (
          controller.signal.aborted ||
          seq !== historyReqSeqRef.current ||
          selectedEventIdRef.current !== targetEventId
        ) {
          return;
        }
        loadedHistoryScope.current = scope;
        setHistory(res);
        setHistoryError(null);
      } catch (err) {
        if (
          (err instanceof DOMException && err.name === 'AbortError') ||
          controller.signal.aborted ||
          seq !== historyReqSeqRef.current ||
          selectedEventIdRef.current !== targetEventId
        ) {
          return;
        }
        if (!skipSpinner) setHistoryError(getFriendlyErrorMessage(err));
      } finally {
        if (activeSameController(historyAbortRef.current, controller)) {
          historyAbortRef.current = null;
          historyRefreshPending.current = false;
        }
        if (seq === historyReqSeqRef.current && selectedEventIdRef.current === targetEventId && !skipSpinner) {
          setHistoryLoading(false);
        }
      }
    },
    [],
  );

  const refreshFromStream = () => setProgressRevision((revision) => revision + 1);
  useEventStream({
    module: 'realtime.checkin',
    topics: selectedEventId ? [`event:${selectedEventId}:checkins`] : [],
    enabled: Boolean(selectedEventId),
    onEvent: refreshFromStream,
    onResync: refreshFromStream,
  });

  // A confirmed receipt refreshes both views if its event is still selected.
  const refreshAfterOnlineReceipt = useCallback((eventId: string) => {
    if (mountedRef.current && selectedEventIdRef.current === eventId) {
      setProgressRevision((revision) => revision + 1);
    }
  }, []);

  const refreshOfflineState = useCallback(async (targetEventId: string) => {
    if (!targetEventId) {
      setOfflinePackSummary(null);
      setPendingCount(0);
      setPendingDeadline(null);
      setQuarantinedCount(0);
      return;
    }
    try {
      const [packData, pending, quarantined] = await Promise.all([
        loadOfflinePack(targetEventId),
        getOwnPendingSummary(targetEventId),
        listOwnQuarantined(targetEventId),
      ]);
      if (selectedEventIdRef.current !== targetEventId || !mountedRef.current) return;
      setOfflinePackSummary(packData?.summary ?? null);
      setPendingCount(pending.count);
      setPendingDeadline(pending.syncClosesAt);
      setQuarantinedCount(quarantined.count);
      setSessionEndsAt(getOwnSessionEndsAt());
    } catch {
      if (selectedEventIdRef.current === targetEventId && mountedRef.current) {
        setOfflinePackSummary(null);
        setPendingCount(0);
        setPendingDeadline(null);
        setQuarantinedCount(0);
      }
    }
  }, []);

  // Another tab, the account menu or the store's own checks changed the owner's records.
  useEffect(
    () => subscribeOfflineCheckIns(() => void refreshOfflineState(selectedEventIdRef.current)),
    [refreshOfflineState],
  );

  // A check-in page runs the legacy v1 move after a fresh bootstrap (ADR 3.10.6).
  useEffect(() => {
    void runLegacyMoveWithFreshBootstrap()
      .then((result) => {
        if (result === 'moved' && mountedRef.current) void refreshOfflineState(selectedEventIdRef.current);
      })
      .catch(() => undefined);
  }, [refreshOfflineState]);

  // "Extend session" from `sliding_renewal_threshold_seconds` before the session ends (ADR 3.10.4).
  useEffect(() => {
    const delay = sessionEndsAt === null ? null : Math.max(0, sessionEndsAt - SESSION_RENEWAL_WINDOW_MS - offlineNow());
    const update = window.setTimeout(() => setSessionEndsSoon(delay === 0), 0);
    const flip = delay !== null && delay > 0
      ? window.setTimeout(() => setSessionEndsSoon(true), Math.min(delay, 2_147_483_647))
      : undefined;
    return () => {
      window.clearTimeout(update);
      window.clearTimeout(flip);
    };
  }, [sessionEndsAt]);

  const extendSession = useCallback(async () => {
    setRenewingSession(true);
    setRenewError(null);
    try {
      const renewed = await renewCurrentSession();
      noteOwnerSessionExpiry(renewed.user.id, renewed.expires_in);
      if (mountedRef.current) setSessionEndsAt(getOwnSessionEndsAt());
    } catch (err) {
      if (mountedRef.current) setRenewError(getFriendlyErrorMessage(err));
    } finally {
      if (mountedRef.current) setRenewingSession(false);
    }
  }, []);

  const selectedEventTitle = selectedEvent?.title ?? null;
  const syncPendingNow = useCallback(
    async (targetEventId = selectedEventIdRef.current): Promise<SyncCheckInsResponse | null> => {
      if (!targetEventId || syncInFlightRef.current) return null;
      syncInFlightRef.current = true;
      setSyncingOutbox(true);
      setSyncError(null);
      try {
        const run = await writeOffline(() => syncOwnPendingCheckIns({ eventId: targetEventId }));
        const result = run.events.find((event) => event.eventId === targetEventId) ?? null;
        if (!result) return null;
        if (result.report) {
          if (mountedRef.current && navigator.onLine) setApiUnavailable(false);
          refreshAfterOnlineReceipt(targetEventId);
        }
        if (!mountedRef.current || selectedEventIdRef.current !== targetEventId) return result.report;
        if (result.report) setLastSyncReport(result.report);
        if (result.error) {
          setSyncError(offlineSyncErrorMessage(result.error, selectedEventTitle, result.remaining));
        }
        await refreshOfflineState(targetEventId);
        return result.report;
      } catch (err) {
        if (mountedRef.current && selectedEventIdRef.current === targetEventId) {
          setSyncError(getFriendlyErrorMessage(err));
        }
        return null;
      } finally {
        syncInFlightRef.current = false;
        if (mountedRef.current) {
          setSyncingOutbox(false);
        }
      }
    },
    [refreshAfterOnlineReceipt, refreshOfflineState, selectedEventTitle, writeOffline],
  );

  const downloadPack = useCallback(async () => {
    const targetEventId = selectedEventIdRef.current;
    if (!targetEventId || downloadingPack) return;
    setDownloadingPack(true);
    setPackError(null);
    try {
      const pack = await getEventCheckInPack(targetEventId);
      const summary = await writeOffline(() => saveOfflinePack(pack));
      if (!mountedRef.current || selectedEventIdRef.current !== targetEventId) return;
      setOfflinePackSummary(summary);
      setSessionEndsAt(getOwnSessionEndsAt());
      setLastSyncReport(null);
    } catch (err) {
      // The pack download's `check_in_window_closed`, 403 and 404 purge the roster only; pending
      // check-ins end only on the sync endpoint's answer (A1, MA-T13-25).
      if (
        err instanceof ApiError &&
        (err.code === 'check_in_window_closed' || err.status === 403 || err.status === 404)
      ) {
        await writeOffline(() => deleteOfflinePack(targetEventId));
        if (mountedRef.current && selectedEventIdRef.current === targetEventId) setOfflinePackSummary(null);
      }
      if (mountedRef.current && selectedEventIdRef.current === targetEventId) {
        setPackError(getFriendlyErrorMessage(err));
      }
    } finally {
      if (mountedRef.current) {
        setDownloadingPack(false);
      }
    }
  }, [downloadingPack, writeOffline]);

  const removePack = useCallback(async () => {
    const targetEventId = selectedEventIdRef.current;
    if (!targetEventId) return;
    // "Clear cached pack": the attendee list only; pending check-ins stay (ADR 3.10.4).
    await writeOffline(() => deleteOfflinePack(targetEventId));
    if (mountedRef.current && selectedEventIdRef.current === targetEventId) {
      setOfflinePackSummary(null);
      setPackError(null);
    }
  }, [writeOffline]);

  useEffect(() => {
    if (typeof window === 'undefined') return undefined;
    const handleOnline = () => {
      setBrowserOffline(false);
      void syncPendingNow();
    };
    const handleOffline = () => {
      setBrowserOffline(true);
    };
    window.addEventListener('online', handleOnline);
    window.addEventListener('offline', handleOffline);
    return () => {
      window.removeEventListener('online', handleOnline);
      window.removeEventListener('offline', handleOffline);
    };
  }, [syncPendingNow]);

  // Reset view state and reload the offline pack when the event or history filters change.
  useEffect(() => {
    let cancelled = false;
    queueMicrotask(() => {
      if (cancelled) return;
      setManualFieldError(null);
      loadedHistoryScope.current = null;
      setHistory(null);
      setHistoryError(null);
      setPackError(null);
      setSyncError(null);
      setLastSyncReport(null);
      if (!selectedEventId) {
        setOfflinePackSummary(null);
        setPendingCount(0);
        setPendingDeadline(null);
        setQuarantinedCount(0);
        return;
      }
      void refreshOfflineState(selectedEventId);
    });
    return () => { cancelled = true; };
  }, [historyPage, historyRoleFilter, refreshOfflineState, selectedEventId]);

  useLayoutEffect(() => {
    let cancelled = false;
    queueMicrotask(() => {
      if (!cancelled) void fetchHistory(selectedEventId, historyPage, historyRoleFilter, true);
    });
    return () => {
      cancelled = true;
      historyAbortRef.current?.abort();
    };
  }, [fetchHistory, historyPage, historyRoleFilter, progressRevision, selectedEventId]);

  const handleSelectEvent = (eventId: string) => {
    autoSelectPendingRef.current = false;
    setHistoryPage(1);
    setHistoryRoleFilter('all');
    setManualFieldError(null);
    setManualOpen(false);
    setSessionLog([]);
    setChooserOpenedFor(null);
    const next = new URLSearchParams();
    next.set('event_id', eventId);
    setSearchParams(next);
  };

  /**
   * Shared transactional admission caller for manual ID (Task 5) and QR scanner (Task 6).
   * Captures `eventId` at submission time, keeps the write running when switching events,
   * and binds the outcome exclusively to `eventId`.
   */
  const offlinePackEventId = offlinePackSummary?.eventId;
  const sendCredential = useCallback(
    async (eventId: string, credential: CheckInCredential): Promise<boolean> => {
      setSubmitting(true);
      setManualFieldError(null);

      const publishOutcome = (outcome: CheckInSubmissionOutcome, offline = false) => {
        if (!mountedRef.current) return false;
        setOutcomesByEvent((prev) => ({ ...prev, [eventId]: outcome }));
        if (selectedEventIdRef.current !== eventId) return outcome.kind === 'response';

        if (credential.method === 'qr') {
          if (outcome.kind === 'response') {
            setSessionLog((prev) => [outcome.response, ...prev].slice(0, 10));
          }
          playFeedback(outcome.kind === 'response' ? outcome.response.result : 'error');
        }
        if (outcome.kind !== 'response') return false;

        if (credential.method === 'manual') {
          setManualInput('');
          setManualOpen(false);
        }
        if (offline) {
          void refreshOfflineState(eventId);
        } else {
          refreshAfterOnlineReceipt(eventId);
        }
        return true;
      };

      const verifyOffline = async () => {
        const result = await writeOffline(() => verifyOfflineCredential(eventId, credential, {
          id: authUser?.id ?? 'staff',
          name: authUser?.name ?? 'Gate staff',
        }));
        return publishOutcome(result.kind === 'verified'
          ? { kind: 'response', response: result.response, credential }
          : { kind: 'error', message: result.message, credential }, true);
      };

      try {
        if (browserOffline && offlinePackEventId === eventId) return await verifyOffline();

        try {
          const response = await apiFetch<CheckInResponse>(
            `/api/v1/admin/events/${encodeURIComponent(eventId)}/check-ins`,
            { method: 'POST', body: credential, retryOnTransient: false },
          );
          if (mountedRef.current) setApiUnavailable(false);
          return publishOutcome({ kind: 'response', response, credential });
        } catch (err) {
          if (!mountedRef.current) return false;
          const uncertain = isUncertainCheckInError(err);
          if (uncertain) {
            const fallbackPack = await loadOfflinePack(eventId).catch(() => null);
            if (fallbackPack && mountedRef.current) {
              setApiUnavailable(true);
              return await verifyOffline();
            }
          }
          return publishOutcome({
            kind: uncertain ? 'uncertain' : 'error',
            message: getCheckInErrorMessage(err),
            credential,
          });
        }
      } catch (err) {
        return publishOutcome({ kind: 'error', message: getFriendlyErrorMessage(err), credential });
      } finally {
        inFlightRef.current = false;
        if (mountedRef.current) setSubmitting(false);
      }
    },
    [
      authUser?.id, authUser?.name, browserOffline, offlinePackEventId, playFeedback,
      refreshAfterOnlineReceipt, refreshOfflineState, writeOffline,
    ],
  );

  // Signal contention before the scanner pauses or records the decoded code.
  const submitCredential = (eventId: string, credential: CheckInCredential) => {
    if (!eventId || inFlightRef.current) return 'busy';
    inFlightRef.current = true;
    return sendCredential(eventId, credential);
  };

  const submitGuest = async (eventId: string, participationId: string) => {
    if (inFlightRef.current || browserOffline || apiUnavailable || selectedEventIdRef.current !== eventId) return;
    inFlightRef.current = true;
    setSubmitting(true);
    primeAudio();
    try {
      const response = await apiFetch<CheckInResponse>(
        `/api/v1/admin/events/${encodeURIComponent(eventId)}/check-in/participations/${encodeURIComponent(participationId)}`,
        { method: 'POST', retryOnTransient: false },
      );
      if (!mountedRef.current || selectedEventIdRef.current !== eventId) return;
      playFeedback(response.result);
      refreshAfterOnlineReceipt(eventId);
      return response;
    } catch (err) {
      if (!mountedRef.current || selectedEventIdRef.current !== eventId) return;
      playFeedback('error');
      throw err;
    } finally {
      inFlightRef.current = false;
      if (mountedRef.current) setSubmitting(false);
    }
  };

  const retryCredential = async (eventId: string, credential: CheckInCredential) => {
    const confirmed = await submitCredential(eventId, credential);
    if (confirmed === true && scanMode === 'express' && credential.method === 'qr' &&
        selectedEventIdRef.current === eventId && mountedRef.current) {
      setScannerRestartToken((token) => token + 1);
    }
  };

  const handleManualSubmit = (e: React.FormEvent<HTMLFormElement>) => {
    e.preventDefault();
    if (!selectedEventId || inFlightRef.current) return;

    const normalized = normalizeTicketIdInput(manualInput);
    if (!normalized) {
      setManualFieldError(
        'Invalid ticket code. Enter exactly 20 hexadecimal characters (for example: 7A2F-9C10-BD63-E084-52AC).',
      );
      manualInputRef.current?.focus();
      return;
    }

    setManualFieldError(null);
    void submitCredential(selectedEventId, {
      method: 'manual',
      ticket_id: normalized,
    });
  };

  const prepareNextScan = useCallback(() => {
    if (!selectedEventId) return;
    const restartCamera = outcomesByEvent[selectedEventId]?.credential.method === 'qr';
    setOutcomesByEvent((prev) => {
      const next = { ...prev };
      delete next[selectedEventId];
      return next;
    });
    if (restartCamera) setScannerRestartToken((token) => token + 1);
  }, [outcomesByEvent, selectedEventId]);

  const [, setWindowRevision] = useState(0);
  const availability = selectedEvent
    ? describeEventAdmissionAvailability(selectedEvent)
    : { hardBlocked: true, canDownloadPack: false, notice: null };
  const windowBounds = selectedEvent
    ? computeCheckInWindowBounds(selectedEvent.starts_at, selectedEvent.ends_at)
    : { opensAtIso: null, closesAtIso: null };
  const { opensAtIso, closesAtIso } = windowBounds;
  const selectedStatus = selectedEvent?.status;
  useEffect(() => {
    if (selectedStatus !== 'published') return;
    let timer: number | undefined;
    const refreshAtBoundary = () => {
      const now = Date.now();
      const nextBoundary = [opensAtIso, closesAtIso]
        .map((instant) => instant ? Date.parse(instant) : NaN)
        .find((instant) => instant > now);
      if (nextBoundary === undefined) return;
      timer = window.setTimeout(() => {
        setWindowRevision((revision) => revision + 1);
        refreshAtBoundary();
      }, Math.min(nextBoundary - now, 2_147_483_647));
    };
    refreshAtBoundary();
    return () => window.clearTimeout(timer);
  }, [opensAtIso, closesAtIso, selectedStatus]);

  const currentOutcome = selectedEventId ? (outcomesByEvent[selectedEventId] ?? null) : null;

  useEffect(() => {
    if (scanMode !== 'express' || currentOutcome?.kind !== 'response' || !selectedEventId) {
      return undefined;
    }
    const timer = window.setTimeout(() => {
      setOutcomesByEvent((prev) => {
        const next = { ...prev };
        delete next[selectedEventId];
        return next;
      });
    }, 2500);
    return () => window.clearTimeout(timer);
  }, [currentOutcome, scanMode, selectedEventId]);

  const describedByIds = [
    'manual-ticket-id-hint',
    manualFieldError ? 'manual-ticket-id-error' : null,
  ]
    .filter(Boolean)
    .join(' ');
  return {
    selectedEventId, chooserOpen, setChooserOpen, searchInput, setSearchInput, statusFilter,
    setStatusFilter, eventsPage, setEventsPage, eventsPageMeta, eventsResult, eventsLoading, eventsError, retryEvents,
    selectedEvent, selectedEventLoading, selectedEventError, manualInput, setManualInput,
    manualFieldError, setManualFieldError, submitting, historyRoleFilter, setHistoryRoleFilter, historyPage,
    setHistoryPage, history, historyLoading, historyError, progressRevision, manualInputRef, handleSelectEvent,
    submitCredential, submitGuest, retryCredential, handleManualSubmit, availability, windowBounds, currentOutcome,
    describedByIds, fetchHistory, refreshAfterOnlineReceipt, scanMode, setScanMode, feedbackEnabled, setFeedbackEnabled,
    manualOpen, setManualOpen, scannerRestartToken, prepareNextScan, sessionLog,
    primeAudio, playFeedback,
    isGlobalAdmin, browserOffline, isOffline: browserOffline || apiUnavailable, offlinePackSummary,
    pendingCount, pendingDeadline, quarantinedCount, sessionEndsSoon, renewingSession, renewError, extendSession,
    downloadingPack, packError,
    syncingOutbox, syncError, lastSyncReport, downloadPack, removePack, syncPendingNow,
  };
}

function activeSameController(
  current: AbortController | null,
  target: AbortController,
): boolean {
  return current === target;
}

export type AdminCheckInModel = ReturnType<typeof useAdminCheckIn>;
