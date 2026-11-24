import { useCallback, useEffect, useRef, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { useSafeAuthUser } from '../../../components/admin/useSafeAuthUser';
import {
  apiFetch,
  getEventCheckInPack,
  listMyStaffEvents,
  syncEventCheckIns,
} from '../../../lib/api';
import { getCheckInErrorMessage, getFriendlyErrorMessage, isUncertainCheckInError } from '../../../lib/errors';
import {
  applyOfflineSyncOutcome,
  deleteOfflinePack,
  loadOfflineOutbox,
  loadOfflinePack,
  saveOfflinePack,
  verifyOfflineCredential,
  type OfflinePackSummary,
  type QueuedOfflineCheckIn,
} from '../../../lib/offlineCheckInStore';
import { computeCheckInWindowBounds, normalizeTicketIdInput } from '../../../lib/tickets';
import type {
  AdminEventSummaryView,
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

export type CheckInEventOption = AdminEventSummaryView | StaffEventSummaryView;

export function useAdminCheckIn() {
  const authUser = useSafeAuthUser();
  const isGlobalAdmin = !authUser || authUser.role === 'admin';
  const [searchParams, setSearchParams] = useSearchParams();
  const selectedEventId = searchParams.get('event_id')?.trim() || '';

  // Event chooser state
  const [chooserOpen, setChooserOpen] = useState<boolean>(() => !selectedEventId);
  const [searchInput, setSearchInput] = useState('');
  const [debouncedQuery, setDebouncedQuery] = useState('');
  const [statusFilter, setStatusFilter] = useState<EventStatus | 'all'>('all');
  const [eventsPage, setEventsPage] = useState(1);
  const [eventsResult, setEventsResult] = useState<ListResponse<CheckInEventOption> | null>(null);
  const [eventsLoading, setEventsLoading] = useState(true);
  const [eventsError, setEventsError] = useState<string | null>(null);

  // Selected event details
  const [selectedEvent, setSelectedEvent] = useState<EventSummaryView | StaffEventSummaryView | null>(null);
  const [selectedEventLoading, setSelectedEventLoading] = useState(false);
  const [selectedEventError, setSelectedEventError] = useState<string | null>(null);

  // Offline check-in pack & sync state (Finding 30)
  const [isOffline, setIsOffline] = useState<boolean>(() =>
    typeof navigator !== 'undefined' ? !navigator.onLine : false,
  );
  const [offlinePackSummary, setOfflinePackSummary] = useState<OfflinePackSummary | null>(null);
  const [offlineOutbox, setOfflineOutbox] = useState<QueuedOfflineCheckIn[]>([]);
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
  const [scanMode, setScanMode] = useState<'standard' | 'express'>('standard');
  const [feedbackEnabled, setFeedbackEnabled] = useState(true);
  const [manualOpen, setManualOpen] = useState(false);
  const [scannerRestartToken, setScannerRestartToken] = useState(0);
  const [sessionLog, setSessionLog] = useState<CheckInResponse[]>([]);

  // History state for currently selected event
  const [historyRoleFilter, setHistoryRoleFilter] = useState<'all' | ViewerParticipationType>(
    'all',
  );
  const [historyPage, setHistoryPage] = useState(1);
  const [history, setHistory] = useState<CheckInHistoryResponse | null>(null);
  const [historyLoading, setHistoryLoading] = useState(false);
  const [historyError, setHistoryError] = useState<string | null>(null);

  const inFlightRef = useRef(false);
  const mountedRef = useRef(true);
  const selectedEventIdRef = useRef(selectedEventId);
  selectedEventIdRef.current = selectedEventId;

  const manualInputRef = useRef<HTMLInputElement | null>(null);
  const historyAbortRef = useRef<AbortController | null>(null);
  const historyReqSeqRef = useRef(0);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      historyAbortRef.current?.abort();
    };
  }, []);

  // Debounce event search
  useEffect(() => {
    const timer = window.setTimeout(() => {
      const trimmed = searchInput.trim();
      setDebouncedQuery(trimmed.length >= 2 ? trimmed : '');
      setEventsPage(1);
    }, 250);
    return () => window.clearTimeout(timer);
  }, [searchInput]);

  // Load event list (global admins see all events; scoped staff see assigned events via API-121)
  useEffect(() => {
    const controller = new AbortController();
    setEventsLoading(true);
    setEventsError(null);

    const requestPromise: Promise<ListResponse<CheckInEventOption>> = isGlobalAdmin
      ? apiFetch<ListResponse<AdminEventSummaryView>>('/api/v1/admin/events', {
          query: {
            status: statusFilter === 'all' ? undefined : statusFilter,
            sort: '-starts_at',
            q: debouncedQuery || undefined,
            page: eventsPage,
            page_size: 20,
          },
          signal: controller.signal,
        })
      : listMyStaffEvents({
          status:
            statusFilter === 'all' || statusFilter === 'draft'
              ? undefined
              : statusFilter,
          sort: '-starts_at',
          q: debouncedQuery || undefined,
          page: eventsPage,
          page_size: 20,
          signal: controller.signal,
        });

    requestPromise
      .then((res) => {
        if (controller.signal.aborted) return;
        setEventsResult(res);
      })
      .catch((err) => {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (!controller.signal.aborted) {
          setEventsError(getFriendlyErrorMessage(err));
        }
      })
      .finally(() => {
        if (!controller.signal.aborted) {
          setEventsLoading(false);
        }
      });

    return () => controller.abort();
  }, [debouncedQuery, eventsPage, isGlobalAdmin, statusFilter]);

  // Load selected event details (cancels stale read on event change)
  useEffect(() => {
    if (!selectedEventId) {
      setSelectedEvent(null);
      setSelectedEventError(null);
      setSelectedEventLoading(false);
      setChooserOpen(true);
      return undefined;
    }

    const fromList = eventsResult?.data.find((ev) => ev.id === selectedEventId) ?? null;
    if (fromList) {
      setSelectedEvent(fromList);
    }

    const controller = new AbortController();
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

    return () => controller.abort();
  }, [eventsResult, selectedEventId]);

  const fetchHistory = useCallback(
    async (targetEventId: string, pageArg: number, roleArg: 'all' | ViewerParticipationType) => {
      if (!targetEventId) {
        historyAbortRef.current?.abort();
        historyAbortRef.current = null;
        setHistory(null);
        setHistoryError(null);
        setHistoryLoading(false);
        return;
      }

      historyAbortRef.current?.abort();
      const controller = new AbortController();
      historyAbortRef.current = controller;
      const seq = ++historyReqSeqRef.current;

      setHistoryLoading(true);
      setHistoryError(null);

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
        setHistory(res);
      } catch (err) {
        if (
          (err instanceof DOMException && err.name === 'AbortError') ||
          controller.signal.aborted ||
          seq !== historyReqSeqRef.current ||
          selectedEventIdRef.current !== targetEventId
        ) {
          return;
        }
        setHistoryError(getFriendlyErrorMessage(err));
      } finally {
        if (activeSameController(historyAbortRef.current, controller)) {
          historyAbortRef.current = null;
        }
        if (seq === historyReqSeqRef.current && selectedEventIdRef.current === targetEventId) {
          setHistoryLoading(false);
        }
      }
    },
    [],
  );

  const refreshOfflineState = useCallback(async (targetEventId: string) => {
    if (!targetEventId) {
      setOfflinePackSummary(null);
      setOfflineOutbox([]);
      return;
    }
    try {
      const [packData, outbox] = await Promise.all([
        loadOfflinePack(targetEventId),
        loadOfflineOutbox(targetEventId),
      ]);
      if (selectedEventIdRef.current !== targetEventId || !mountedRef.current) return;
      setOfflinePackSummary(packData?.summary ?? null);
      setOfflineOutbox(outbox);
    } catch {
      if (selectedEventIdRef.current === targetEventId && mountedRef.current) {
        setOfflinePackSummary(null);
        setOfflineOutbox([]);
      }
    }
  }, []);

  const syncPendingNow = useCallback(
    async (targetEventId = selectedEventIdRef.current): Promise<SyncCheckInsResponse | null> => {
      if (!targetEventId) return null;
      const outbox = await loadOfflineOutbox(targetEventId);
      if (outbox.length === 0) return null;

      const batch = outbox.slice(0, 500);
      setSyncingOutbox(true);
      setSyncError(null);
      try {
        const report = await syncEventCheckIns(targetEventId, {
          entries: batch.map((entry) => ({
            ticket_id: entry.ticket_id,
            method: entry.method,
            scanned_at: entry.scanned_at,
          })),
        });
        const nextSummary = await applyOfflineSyncOutcome(targetEventId, batch.length, report);
        if (!mountedRef.current || selectedEventIdRef.current !== targetEventId) return report;
        const remainingOutbox = await loadOfflineOutbox(targetEventId);
        setOfflineOutbox(remainingOutbox);
        setOfflinePackSummary(nextSummary);
        setLastSyncReport(report);
        void fetchHistory(targetEventId, historyPage, historyRoleFilter);
        return report;
      } catch (err) {
        if (mountedRef.current && selectedEventIdRef.current === targetEventId) {
          setSyncError(getFriendlyErrorMessage(err));
        }
        return null;
      } finally {
        if (mountedRef.current) {
          setSyncingOutbox(false);
        }
      }
    },
    [fetchHistory, historyPage, historyRoleFilter],
  );

  const downloadPack = useCallback(async () => {
    const targetEventId = selectedEventIdRef.current;
    if (!targetEventId || downloadingPack) return;
    setDownloadingPack(true);
    setPackError(null);
    try {
      const pack = await getEventCheckInPack(targetEventId);
      const summary = await saveOfflinePack(pack);
      if (!mountedRef.current || selectedEventIdRef.current !== targetEventId) return;
      setOfflinePackSummary(summary);
      setLastSyncReport(null);
    } catch (err) {
      if (mountedRef.current && selectedEventIdRef.current === targetEventId) {
        setPackError(getFriendlyErrorMessage(err));
      }
    } finally {
      if (mountedRef.current) {
        setDownloadingPack(false);
      }
    }
  }, [downloadingPack]);

  const removePack = useCallback(async () => {
    const targetEventId = selectedEventIdRef.current;
    if (!targetEventId) return;
    await deleteOfflinePack(targetEventId);
    if (mountedRef.current && selectedEventIdRef.current === targetEventId) {
      setOfflinePackSummary(null);
      setPackError(null);
    }
  }, []);

  useEffect(() => {
    if (typeof window === 'undefined') return undefined;
    const handleOnline = () => {
      setIsOffline(false);
      void syncPendingNow();
    };
    const handleOffline = () => {
      setIsOffline(true);
    };
    window.addEventListener('online', handleOnline);
    window.addEventListener('offline', handleOffline);
    return () => {
      window.removeEventListener('online', handleOnline);
      window.removeEventListener('offline', handleOffline);
    };
  }, [syncPendingNow]);

  // Reset per-event view filters and reload history + offline state when selected event changes
  useEffect(() => {
    setManualFieldError(null);
    setHistory(null);
    setHistoryError(null);
    setPackError(null);
    setSyncError(null);
    setLastSyncReport(null);
    if (!selectedEventId) {
      setOfflinePackSummary(null);
      setOfflineOutbox([]);
      return undefined;
    }
    void refreshOfflineState(selectedEventId);
    void fetchHistory(selectedEventId, historyPage, historyRoleFilter);
    return () => {
      historyAbortRef.current?.abort();
    };
  }, [fetchHistory, historyPage, historyRoleFilter, refreshOfflineState, selectedEventId]);

  const handleSelectEvent = (eventId: string) => {
    setHistoryPage(1);
    setHistoryRoleFilter('all');
    setManualFieldError(null);
    setManualOpen(false);
    setSessionLog([]);
    setChooserOpen(false);
    const next = new URLSearchParams();
    next.set('event_id', eventId);
    setSearchParams(next);
  };

  /**
   * Shared transactional admission caller for manual ID (Task 5) and QR scanner (Task 6).
   * Captures `eventId` at submission time, enforces a synchronous in-flight guard, never cancels
   * the server write when switching events, and binds the outcome exclusively to `eventId`.
   */
  const submitCredential = useCallback(
    async (
      eventId: string,
      credential:
        | { method: 'qr'; qr_payload: string }
        | { method: 'manual'; ticket_id: string },
    ): Promise<boolean> => {
      if (!eventId || inFlightRef.current) {
        return false;
      }
      inFlightRef.current = true;
      setSubmitting(true);
      setManualFieldError(null);

      try {
        if (isOffline && offlinePackSummary?.eventId === eventId) {
          const offlineResult = await verifyOfflineCredential(eventId, credential, {
            id: authUser?.id ?? 'staff',
            name: authUser?.name ?? 'Gate staff',
          });
          if (!mountedRef.current) return false;
          if (offlineResult.kind === 'verified') {
            setOutcomesByEvent((prev) => ({
              ...prev,
              [eventId]: { kind: 'response', response: offlineResult.response, credential },
            }));
            if (credential.method === 'qr') {
              setSessionLog((prev) => [offlineResult.response, ...prev].slice(0, 10));
            }
            if (selectedEventIdRef.current === eventId) {
              if (credential.method === 'manual') {
                setManualInput('');
                setManualOpen(false);
              }
              void refreshOfflineState(eventId);
            }
            if (scanMode === 'express' && credential.method === 'qr' && feedbackEnabled) {
              playExpressFeedback();
            }
            return true;
          }
          setOutcomesByEvent((prev) => ({
            ...prev,
            [eventId]: { kind: 'error', message: offlineResult.message, credential },
          }));
          return false;
        }

        const result = await apiFetch<CheckInResponse>(
          `/api/v1/admin/events/${encodeURIComponent(eventId)}/check-ins`,
          {
            method: 'POST',
            body: credential,
            retryOnTransient: false,
          },
        );
        if (!mountedRef.current) return false;

        setOutcomesByEvent((prev) => ({
          ...prev,
          [eventId]: { kind: 'response', response: result, credential },
        }));
        if (credential.method === 'qr') {
          setSessionLog((prev) => [result, ...prev].slice(0, 10));
        }

        if (selectedEventIdRef.current === eventId) {
          if (credential.method === 'manual') {
            setManualInput('');
            setManualOpen(false);
          }
          void fetchHistory(eventId, historyPage, historyRoleFilter);
        }
        if (scanMode === 'express' && credential.method === 'qr' && feedbackEnabled) {
          playExpressFeedback();
        }
        return true;
      } catch (err) {
        if (!mountedRef.current) return false;

        if (isUncertainCheckInError(err)) {
          const fallbackPack = await loadOfflinePack(eventId).catch(() => null);
          if (fallbackPack && mountedRef.current) {
            setIsOffline(true);
            const offlineResult = await verifyOfflineCredential(eventId, credential, {
              id: authUser?.id ?? 'staff',
              name: authUser?.name ?? 'Gate staff',
            });
            if (!mountedRef.current) return false;
            if (offlineResult.kind === 'verified') {
              setOutcomesByEvent((prev) => ({
                ...prev,
                [eventId]: { kind: 'response', response: offlineResult.response, credential },
              }));
              if (credential.method === 'qr') {
                setSessionLog((prev) => [offlineResult.response, ...prev].slice(0, 10));
              }
              if (selectedEventIdRef.current === eventId) {
                if (credential.method === 'manual') {
                  setManualInput('');
                  setManualOpen(false);
                }
                void refreshOfflineState(eventId);
              }
              if (scanMode === 'express' && credential.method === 'qr' && feedbackEnabled) {
                playExpressFeedback();
              }
              return true;
            }
            setOutcomesByEvent((prev) => ({
              ...prev,
              [eventId]: { kind: 'error', message: offlineResult.message, credential },
            }));
            return false;
          }

          setOutcomesByEvent((prev) => ({
            ...prev,
            [eventId]: {
              kind: 'uncertain',
              message: getCheckInErrorMessage(err),
              credential,
            },
          }));
        } else {
          setOutcomesByEvent((prev) => ({
            ...prev,
            [eventId]: {
              kind: 'error',
              message: getCheckInErrorMessage(err),
              credential,
            },
          }));
        }
        return false;
      } finally {
        inFlightRef.current = false;
        if (mountedRef.current) {
          setSubmitting(false);
        }
      }
    },
    [
      authUser?.id,
      authUser?.name,
      feedbackEnabled,
      fetchHistory,
      historyPage,
      historyRoleFilter,
      isOffline,
      offlinePackSummary?.eventId,
      refreshOfflineState,
      scanMode,
    ],
  );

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

  const availability = selectedEvent
    ? describeEventAdmissionAvailability(selectedEvent)
    : { hardBlocked: true, notice: null };
  const windowBounds = selectedEvent
    ? computeCheckInWindowBounds(selectedEvent.starts_at, selectedEvent.ends_at)
    : { opensAtIso: null, closesAtIso: null };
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
    setStatusFilter, setEventsPage, eventsResult, eventsLoading, eventsError,
    selectedEvent, selectedEventLoading, selectedEventError, manualInput, setManualInput,
    manualFieldError, setManualFieldError, submitting, historyRoleFilter, setHistoryRoleFilter, historyPage,
    setHistoryPage, history, historyLoading, historyError, manualInputRef, handleSelectEvent,
    submitCredential, handleManualSubmit, availability, windowBounds, currentOutcome,
    describedByIds, fetchHistory, scanMode, setScanMode, feedbackEnabled, setFeedbackEnabled,
    manualOpen, setManualOpen, scannerRestartToken, prepareNextScan, sessionLog,
    isGlobalAdmin, isOffline, offlinePackSummary, offlineOutbox, downloadingPack, packError,
    syncingOutbox, syncError, lastSyncReport, downloadPack, removePack, syncPendingNow,
  };
}

function playExpressFeedback(): void {
  try {
    const reduceMotion = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false;
    if (!reduceMotion && typeof navigator.vibrate === 'function') {
      navigator.vibrate(60);
    }
    const AudioContextClass = window.AudioContext;
    if (!AudioContextClass) return;
    const context = new AudioContextClass();
    const oscillator = context.createOscillator();
    const gain = context.createGain();
    gain.gain.setValueAtTime(0.04, context.currentTime);
    oscillator.connect(gain);
    gain.connect(context.destination);
    oscillator.start();
    oscillator.stop(context.currentTime + 0.08);
    oscillator.addEventListener('ended', () => void context.close(), { once: true });
  } catch {
    // Device feedback is optional and must never block admission.
  }
}

function activeSameController(
  current: AbortController | null,
  target: AbortController,
): boolean {
  return current === target;
}

export type AdminCheckInModel = ReturnType<typeof useAdminCheckIn>;
