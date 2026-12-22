import { useCallback, useEffect, useRef, useState, type RefObject } from 'react';
import { useRealtime } from '../context/RealtimeContext';
import { useEventStream } from '../hooks/useEventStream';
import type { ConditionalFetchResult } from './api';
import { getFriendlyErrorMessage } from './errors';
import type { RealtimeModuleKey } from './realtimeApi';
import { isAccountContextBlockedError } from './requestIdentity';

const BACKOFF_SCHEDULE_MS = [4_000, 8_000, 16_000, 30_000] as const;

export interface ConditionalPollRealtimeOptions {
  module: RealtimeModuleKey;
  topics: string[];
  prefixTopics?: string[];
  fallbackOnlyWhenRealtimeEnabled?: boolean;
  onInvalidate?: () => void;
}

export interface UseConditionalPollOptions<T> {
  enabled?: boolean;
  fetcher: (params: {
    etag: string | null;
    signal: AbortSignal;
  }) => Promise<ConditionalFetchResult<T>>;
  getIntervalMs: (data: T | null) => number;
  jitterMs?: number;
  elementRef?: RefObject<HTMLElement | null>;
  externalVisible?: boolean;
  resetKey?: string | number;
  onData?: (nextData: T, prevData: T | null) => void;
  realtime?: ConditionalPollRealtimeOptions;
}

export interface UseConditionalPollResult<T> {
  data: T | null;
  loading: boolean;
  error: string | null;
  isReconnecting: boolean;
  isOffline: boolean;
  lastSyncedAt: Date | null;
  refresh: () => Promise<void>;
  updateSnapshot: (nextData: T, nextEtag?: string | null) => void;
}

export function computeJitteredInterval(baseMs: number, jitterMs: number): number {
  if (jitterMs <= 0) return baseMs;
  const delta = (Math.random() * 2 - 1) * jitterMs;
  return Math.max(1_000, Math.round(baseMs + delta));
}

export function computeBackoffInterval(errorCount: number): number {
  if (errorCount <= 0) return BACKOFF_SCHEDULE_MS[0];
  const idx = Math.min(errorCount - 1, BACKOFF_SCHEDULE_MS.length - 1);
  return BACKOFF_SCHEDULE_MS[idx];
}

export function useConditionalPoll<T>({
  enabled = true,
  fetcher,
  getIntervalMs,
  jitterMs = 500,
  elementRef,
  externalVisible = true,
  resetKey,
  onData,
  realtime,
}: UseConditionalPollOptions<T>): UseConditionalPollResult<T> {
  const { status: sseStatus, isModuleEnabled } = useRealtime();
  const [data, setData] = useState<T | null>(null);
  const [loading, setLoading] = useState<boolean>(enabled);
  const [error, setError] = useState<string | null>(null);
  const [isReconnecting, setIsReconnecting] = useState<boolean>(false);
  const [isOffline, setIsOffline] = useState<boolean>(() =>
    typeof navigator !== 'undefined' && navigator.onLine === false,
  );
  const [lastSyncedAt, setLastSyncedAt] = useState<Date | null>(null);
  const [isDocumentVisible, setIsDocumentVisible] = useState<boolean>(() =>
    typeof document === 'undefined' ? true : document.visibilityState !== 'hidden',
  );
  const [isOnScreen, setIsOnScreen] = useState<boolean>(true);
  const [errorCount, setErrorCount] = useState<number>(0);

  const etagRef = useRef<string | null>(null);
  const dataRef = useRef<T | null>(null);
  const appliedResetKeyRef = useRef<string | number | undefined>(resetKey);
  const inflightControllerRef = useRef<AbortController | null>(null);
  const fetcherRef = useRef(fetcher);
  const getIntervalMsRef = useRef(getIntervalMs);
  const onDataRef = useRef(onData);

  useEffect(() => {
    fetcherRef.current = fetcher;
  }, [fetcher]);

  useEffect(() => {
    getIntervalMsRef.current = getIntervalMs;
  }, [getIntervalMs]);

  useEffect(() => {
    onDataRef.current = onData;
  }, [onData]);

  const isActiveSurface = enabled && externalVisible && isDocumentVisible && isOnScreen && !isOffline;
  const realtimeModuleActive = Boolean(realtime && isModuleEnabled(realtime.module));
  const shouldSchedulePollTimer = realtime
    ? realtimeModuleActive
      ? sseStatus !== 'live'
      : !realtime.fallbackOnlyWhenRealtimeEnabled
    : true;

  const runFetch = useCallback(
    async (requestedResetKey?: string | number) => {
      await Promise.resolve();

      if (
        requestedResetKey !== undefined &&
        requestedResetKey !== appliedResetKeyRef.current
      ) {
        appliedResetKeyRef.current = requestedResetKey;
        dataRef.current = null;
        etagRef.current = null;
        setData(null);
        setError(null);
        setErrorCount(0);
        setIsReconnecting(false);
        setLastSyncedAt(null);
        setLoading(enabled);
      }

      if (!enabled) {
        setLoading(false);
        return;
      }

      if (typeof navigator !== 'undefined' && navigator.onLine === false) {
        setIsOffline(true);
        setLoading(false);
        return;
      }

      inflightControllerRef.current?.abort();
      const controller = new AbortController();
      inflightControllerRef.current = controller;

      try {
        const result = await fetcherRef.current({
          etag: etagRef.current,
          signal: controller.signal,
        });
        if (controller.signal.aborted) return;

        if (result.etag) {
          etagRef.current = result.etag;
        }
        if (!result.notModified) {
          const prevData = dataRef.current;
          dataRef.current = result.data;
          setData(result.data);
          onDataRef.current?.(result.data, prevData);
        }
        setError(null);
        setErrorCount(0);
        setIsReconnecting(false);
        setLoading(false);
        setLastSyncedAt(new Date());
      } catch (err) {
        if (controller.signal.aborted) return;
        if (err instanceof DOMException && err.name === 'AbortError') return;
        // Blocked by an account transition: no request was sent and the tab is about to reload.
        if (isAccountContextBlockedError(err)) return;

        const message = getFriendlyErrorMessage(err);
        if (dataRef.current !== null) {
          setIsReconnecting(true);
        } else {
          setError(message);
        }
        setErrorCount((prev) => prev + 1);
        setLoading(false);
      }
    },
    [enabled],
  );

  useEffect(() => {
    if (typeof document === 'undefined' || typeof window === 'undefined') return;

    const handleVisibility = () => {
      setIsDocumentVisible(document.visibilityState !== 'hidden');
    };
    const handleOnline = () => {
      setIsOffline(false);
      setErrorCount(0);
    };
    const handleOffline = () => {
      setIsOffline(true);
    };

    document.addEventListener('visibilitychange', handleVisibility);
    window.addEventListener('online', handleOnline);
    window.addEventListener('offline', handleOffline);

    return () => {
      document.removeEventListener('visibilitychange', handleVisibility);
      window.removeEventListener('online', handleOnline);
      window.removeEventListener('offline', handleOffline);
    };
  }, []);

  useEffect(() => {
    const el = elementRef?.current;
    if (!el) return;

    const handleContentVisibility = (event: Event) => {
      const skipped = (event as Event & { skipped?: boolean }).skipped;
      if (typeof skipped === 'boolean') {
        setIsOnScreen(!skipped);
      }
    };
    el.addEventListener('contentvisibilityautostatechange', handleContentVisibility);

    let observer: IntersectionObserver | null = null;
    if (typeof IntersectionObserver !== 'undefined') {
      observer = new IntersectionObserver(
        (entries) => {
          const anyVisible = entries.some((entry) => entry.isIntersecting);
          setIsOnScreen(anyVisible);
        },
        { rootMargin: '150px' },
      );
      observer.observe(el);
    }

    return () => {
      el.removeEventListener('contentvisibilityautostatechange', handleContentVisibility);
      observer?.disconnect();
    };
  }, [elementRef]);

  useEffect(() => {
    if (!isActiveSurface) {
      inflightControllerRef.current?.abort();
      if (!enabled) {
        void Promise.resolve().then(() => setLoading(false));
      }
      return;
    }
    let cancelled = false;
    void Promise.resolve().then(() => {
      if (!cancelled) {
        return runFetch(resetKey);
      }
      return undefined;
    });
    return () => {
      cancelled = true;
      inflightControllerRef.current?.abort();
    };
  }, [isActiveSurface, enabled, resetKey, runFetch]);

  const refresh = useCallback(() => runFetch(), [runFetch]);
  const realtimeOnInvalidateRef = useRef(realtime?.onInvalidate);

  useEffect(() => {
    realtimeOnInvalidateRef.current = realtime?.onInvalidate;
  }, [realtime?.onInvalidate]);

  const handleRealtimeTrigger = useCallback(() => {
    if (!isActiveSurface) return;
    realtimeOnInvalidateRef.current?.();
    void runFetch();
  }, [isActiveSurface, runFetch]);

  useEventStream({
    module: realtime?.module ?? 'realtime.public_events',
    topics: realtime?.topics ?? [],
    prefixTopics: realtime?.prefixTopics,
    enabled: Boolean(realtime && enabled && externalVisible),
    onEvent: handleRealtimeTrigger,
    onResync: handleRealtimeTrigger,
  });

  useEffect(() => {
    if (!isActiveSurface || !shouldSchedulePollTimer) return;

    const delay =
      errorCount > 0
        ? computeBackoffInterval(errorCount)
        : computeJitteredInterval(getIntervalMsRef.current(data), jitterMs);

    const timer = window.setTimeout(() => {
      void runFetch();
    }, delay);

    return () => window.clearTimeout(timer);
  }, [
    isActiveSurface,
    shouldSchedulePollTimer,
    data,
    errorCount,
    jitterMs,
    lastSyncedAt,
    runFetch,
  ]);

  const updateSnapshot = useCallback((nextData: T, nextEtag?: string | null) => {
    const prevData = dataRef.current;
    dataRef.current = nextData;
    if (nextEtag !== undefined) {
      etagRef.current = nextEtag;
    }
    setData(nextData);
    onDataRef.current?.(nextData, prevData);
    setError(null);
    setIsReconnecting(false);
    setErrorCount(0);
    setLoading(false);
    setLastSyncedAt(new Date());
  }, []);

  return {
    data,
    loading,
    error,
    isReconnecting,
    isOffline,
    lastSyncedAt,
    refresh,
    updateSnapshot,
  };
}
