import { useEffect, useMemo, useRef } from 'react';
import { useRealtime } from '../context/RealtimeContext';
import type {
  RealtimeModuleKey,
  RealtimeResyncEvent,
  RealtimeWireEvent,
} from '../lib/realtimeApi';

export interface EventStreamSubscriptionSpec {
  module: RealtimeModuleKey;
  topics: string[];
  prefixTopics?: string[];
  enabled?: boolean;
}

export interface UseEventStreamSubscriptionsOptions {
  subscriptions: EventStreamSubscriptionSpec[];
  enabled?: boolean;
  debounceMs?: number;
  onEvent: (events: RealtimeWireEvent[]) => void;
  onResync?: (resync: RealtimeResyncEvent) => void;
}

export interface UseEventStreamOptions {
  module: RealtimeModuleKey;
  topics: string[];
  prefixTopics?: string[];
  enabled?: boolean;
  debounceMs?: number;
  onEvent: (events: RealtimeWireEvent[]) => void;
  onResync?: (resync: RealtimeResyncEvent) => void;
}

/**
 * Subscribes a single data source to one or more SSE modules/topics while coalescing
 * cross-module invalidation bursts and synchronous `onResync` broadcasts into one callback.
 */
export function useEventStreamSubscriptions({
  subscriptions,
  enabled = true,
  debounceMs = 250,
  onEvent,
  onResync,
}: UseEventStreamSubscriptionsOptions): void {
  const { isModuleEnabled, subscribe } = useRealtime();

  const onEventRef = useRef(onEvent);
  const onResyncRef = useRef(onResync);

  useEffect(() => {
    onEventRef.current = onEvent;
  }, [onEvent]);

  useEffect(() => {
    onResyncRef.current = onResync;
  }, [onResync]);

  const activeSpecs = subscriptions
    .filter((sub) => (sub.enabled ?? true) && isModuleEnabled(sub.module))
    .map((sub) => ({
      module: sub.module,
      topics: sub.topics,
      prefixTopics: sub.prefixTopics ?? [],
    }))
    .filter((sub) => sub.topics.length > 0 || sub.prefixTopics.length > 0);

  const specsKey = JSON.stringify(activeSpecs);

  useEffect(() => {
    if (!enabled || !specsKey || specsKey === '[]') return;
    const parsedSpecs = JSON.parse(specsKey) as Array<{
      module: RealtimeModuleKey;
      topics: string[];
      prefixTopics: string[];
    }>;
    if (parsedSpecs.length === 0) return;

    let buffer: RealtimeWireEvent[] = [];
    let flushTimer: number | null = null;
    let resyncEmittedThisTick = false;
    let disposed = false;

    const flush = () => {
      flushTimer = null;
      if (disposed || buffer.length === 0) return;
      const batch = buffer;
      buffer = [];
      onEventRef.current(batch);
    };

    const unsubscribers = parsedSpecs.map((spec) =>
      subscribe({
        module: spec.module,
        topics: spec.topics,
        prefixTopics: spec.prefixTopics,
        onInvalidate: (event) => {
          buffer.push(event);
          if (debounceMs <= 0) {
            flush();
            return;
          }
          if (flushTimer !== null) {
            window.clearTimeout(flushTimer);
          }
          flushTimer = window.setTimeout(flush, debounceMs);
        },
        onResync: (resync) => {
          if (flushTimer !== null) {
            window.clearTimeout(flushTimer);
            flushTimer = null;
          }
          buffer = [];
          if (resyncEmittedThisTick || disposed) return;
          resyncEmittedThisTick = true;
          Promise.resolve().then(() => {
            resyncEmittedThisTick = false;
          });
          onResyncRef.current?.(resync);
        },
      }),
    );

    return () => {
      disposed = true;
      for (const unsub of unsubscribers) {
        unsub();
      }
      if (flushTimer !== null) {
        window.clearTimeout(flushTimer);
        flushTimer = null;
      }
      buffer = [];
    };
  }, [enabled, specsKey, debounceMs, subscribe]);
}

export function useEventStream({
  module,
  topics,
  prefixTopics,
  enabled = true,
  debounceMs = 250,
  onEvent,
  onResync,
}: UseEventStreamOptions): void {
  const subscriptions = useMemo(
    () => [{ module, topics, prefixTopics }],
    [module, topics, prefixTopics],
  );
  useEventStreamSubscriptions({
    subscriptions,
    enabled,
    debounceMs,
    onEvent,
    onResync,
  });
}
