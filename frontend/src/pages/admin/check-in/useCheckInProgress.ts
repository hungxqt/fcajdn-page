import { useCallback, useEffect, useRef, useState } from 'react';
import { useRealtime } from '../../../context/RealtimeContext';
import { useEventStream } from '../../../hooks/useEventStream';
import { ApiError, apiFetch } from '../../../lib/api';
import type { CheckInProgressView } from '../../../types/generated/CheckInProgressView';

const POLL_INTERVAL_MS = 18_000;
const MAX_BACKOFF_MS = 120_000;

type ProgressError = 'offline' | 'unavailable';
type ProgressState = { summary: CheckInProgressView | null; error: ProgressError | null };

export function useCheckInProgress(eventId: string, revision: number) {
  const { status: sseStatus, isModuleEnabled } = useRealtime();
  const checkInRealtimeEnabled = isModuleEnabled('realtime.checkin');
  const [state, setState] = useState<ProgressState>({ summary: null, error: null });
  const refreshRef = useRef<(() => void) | null>(null);
  const lastRevisionRef = useRef(revision);

  const shouldFallbackPoll = !(checkInRealtimeEnabled && sseStatus === 'live');
  const shouldFallbackPollRef = useRef(shouldFallbackPoll);
  const prevFallbackPollRef = useRef(shouldFallbackPoll);
  useEffect(() => {
    shouldFallbackPollRef.current = shouldFallbackPoll;
  }, [shouldFallbackPoll]);

  const fetchImmediate = useCallback(async (signal?: AbortSignal) => {
    try {
      const summary = await apiFetch<CheckInProgressView>(
        `/api/v1/admin/events/${encodeURIComponent(eventId)}/check-ins/progress`,
        { signal, retryOnTransient: false, timeoutMs: 10_000 },
      );
      if (signal?.aborted) return;
      setState({ summary, error: null });
    } catch {
      // Non-blocking background sync preserves previous progress summary.
    }
  }, [eventId]);

  useEffect(() => {
    const controller = new AbortController();
    let timer: number | undefined;
    let inFlight = false;
    let refreshPending = false;
    let retryDelay = POLL_INTERVAL_MS;
    let retryAt = 0;

    const canPoll = () => !controller.signal.aborted && !document.hidden && navigator.onLine;
    const clearTimer = () => window.clearTimeout(timer);

    const refresh = async () => {
      clearTimer();
      if (!canPoll()) return;
      if (inFlight) {
        refreshPending = true;
        return;
      }

      const retryIn = retryAt - Date.now();
      if (retryIn > 0) {
        timer = window.setTimeout(refresh, retryIn);
        return;
      }

      inFlight = true;
      try {
        const summary = await apiFetch<CheckInProgressView>(
          `/api/v1/admin/events/${encodeURIComponent(eventId)}/check-ins/progress`,
          { signal: controller.signal, retryOnTransient: false, timeoutMs: 10_000 },
        );
        if (controller.signal.aborted) return;
        setState({ summary, error: null });
        retryDelay = POLL_INTERVAL_MS;
        retryAt = 0;
      } catch (error) {
        if (controller.signal.aborted) return;
        const apiError = error instanceof ApiError ? error : null;
        const forbidden = apiError?.status === 401 || apiError?.status === 403 || apiError?.status === 404;
        setState((previous) => ({
          summary: forbidden ? null : previous.summary,
          error: apiError?.status === 0 ? 'offline' : 'unavailable',
        }));
        retryDelay = Math.min(retryDelay * 2, MAX_BACKOFF_MS);
        retryAt = Date.now() + Math.max(retryDelay, (apiError?.retryAfterSeconds ?? 0) * 1_000);
      } finally {
        inFlight = false;
        const refreshNow = refreshPending;
        refreshPending = false;
        if (canPoll() && (refreshNow || shouldFallbackPollRef.current)) {
          const delay = Math.max(retryAt - Date.now(), refreshNow ? 0 : POLL_INTERVAL_MS);
          timer = window.setTimeout(refresh, delay);
        }
      }
    };

    const refreshIfVisible = () => { void refresh(); };
    refreshRef.current = refreshIfVisible;
    document.addEventListener('visibilitychange', refreshIfVisible);
    window.addEventListener('online', refreshIfVisible);
    window.addEventListener('offline', clearTimer);
    queueMicrotask(refreshIfVisible);

    return () => {
      controller.abort();
      clearTimer();
      refreshRef.current = null;
      document.removeEventListener('visibilitychange', refreshIfVisible);
      window.removeEventListener('online', refreshIfVisible);
      window.removeEventListener('offline', clearTimer);
    };
  }, [eventId]);

  useEffect(() => {
    const wasPolling = prevFallbackPollRef.current;
    prevFallbackPollRef.current = shouldFallbackPoll;
    if (!wasPolling && shouldFallbackPoll) {
      refreshRef.current?.();
    }
  }, [shouldFallbackPoll]);

  useEventStream({
    module: 'realtime.checkin',
    topics: eventId ? [`event:${eventId}:checkins`] : [],
    enabled: Boolean(eventId),
    onEvent: () => void fetchImmediate(),
    onResync: () => void fetchImmediate(),
  });

  useEffect(() => {
    if (lastRevisionRef.current === revision) return;
    lastRevisionRef.current = revision;
    refreshRef.current?.();
  }, [revision]);

  return state;
}
