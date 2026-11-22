import { useCallback, useEffect, useRef, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { apiFetch } from '../../../lib/api';
import { getCheckInErrorMessage, getFriendlyErrorMessage, isUncertainCheckInError } from '../../../lib/errors';
import { computeCheckInWindowBounds, normalizeTicketIdInput } from '../../../lib/tickets';
import type { AdminEventSummaryView, CheckInHistoryResponse, CheckInResponse, EventStatus, EventSummaryView,
  EventView, ListResponse, ViewerParticipationType } from '../../../types/api';
import type { CheckInSubmissionOutcome } from '../../../components/check-in/CheckInResult';

import { describeEventAdmissionAvailability } from './checkInAvailability';

export function useAdminCheckIn() {
  const [searchParams, setSearchParams] = useSearchParams();
  const selectedEventId = searchParams.get('event_id')?.trim() || '';

  // Event chooser state
  const [chooserOpen, setChooserOpen] = useState<boolean>(() => !selectedEventId);
  const [searchInput, setSearchInput] = useState('');
  const [debouncedQuery, setDebouncedQuery] = useState('');
  const [statusFilter, setStatusFilter] = useState<EventStatus | 'all'>('all');
  const [eventsPage, setEventsPage] = useState(1);
  const [eventsResult, setEventsResult] = useState<ListResponse<AdminEventSummaryView> | null>(null);
  const [eventsLoading, setEventsLoading] = useState(true);
  const [eventsError, setEventsError] = useState<string | null>(null);

  // Selected event details
  const [selectedEvent, setSelectedEvent] = useState<EventSummaryView | null>(null);
  const [selectedEventLoading, setSelectedEventLoading] = useState(false);
  const [selectedEventError, setSelectedEventError] = useState<string | null>(null);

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

  // Load admin event list
  useEffect(() => {
    const controller = new AbortController();
    setEventsLoading(true);
    setEventsError(null);

    apiFetch<ListResponse<AdminEventSummaryView>>('/api/v1/admin/events', {
      query: {
        status: statusFilter === 'all' ? undefined : statusFilter,
        sort: '-starts_at',
        q: debouncedQuery || undefined,
        page: eventsPage,
        page_size: 20,
      },
      signal: controller.signal,
    })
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
  }, [debouncedQuery, eventsPage, statusFilter]);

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

  // Reset per-event view filters and reload history when selected event changes
  useEffect(() => {
    setManualFieldError(null);
    setHistory(null);
    setHistoryError(null);
    if (!selectedEventId) {
      return undefined;
    }
    void fetchHistory(selectedEventId, historyPage, historyRoleFilter);
    return () => {
      historyAbortRef.current?.abort();
    };
  }, [fetchHistory, historyPage, historyRoleFilter, selectedEventId]);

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
    [feedbackEnabled, fetchHistory, historyPage, historyRoleFilter, scanMode],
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
