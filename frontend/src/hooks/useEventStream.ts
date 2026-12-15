import { useEffect, useMemo, useRef } from 'react';
import { useRealtime } from '../context/RealtimeContext';
import type {
  RealtimeModuleKey,
  RealtimeResyncEvent,
  RealtimeWireEvent,
} from '../lib/realtimeApi';

export interface UseEventStreamOptions {
  module: RealtimeModuleKey;
  topics: string[];
  prefixTopics?: string[];
  enabled?: boolean;
  debounceMs?: number;
  onEvent: (events: RealtimeWireEvent[]) => void;
  onResync?: (resync: RealtimeResyncEvent) => void;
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
  const { isModuleEnabled, subscribe } = useRealtime();
  const moduleEnabled = isModuleEnabled(module);

  const onEventRef = useRef(onEvent);
  const onResyncRef = useRef(onResync);

  useEffect(() => {
    onEventRef.current = onEvent;
  }, [onEvent]);

  useEffect(() => {
    onResyncRef.current = onResync;
  }, [onResync]);

  const topicsKey = useMemo(() => topics.join('\n'), [topics]);
  const prefixKey = useMemo(() => (prefixTopics ?? []).join('\n'), [prefixTopics]);

  useEffect(() => {
    if (!enabled || !moduleEnabled) return;
    const topicList = topicsKey.length > 0 ? topicsKey.split('\n') : [];
    const prefixList = prefixKey.length > 0 ? prefixKey.split('\n') : [];
    if (topicList.length === 0 && prefixList.length === 0) return;

    let buffer: RealtimeWireEvent[] = [];
    let flushTimer: number | null = null;

    const flush = () => {
      flushTimer = null;
      if (buffer.length === 0) return;
      const batch = buffer;
      buffer = [];
      onEventRef.current(batch);
    };

    const unsubscribe = subscribe({
      module,
      topics: topicList,
      prefixTopics: prefixList,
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
        onResyncRef.current?.(resync);
      },
    });

    return () => {
      unsubscribe();
      if (flushTimer !== null) {
        window.clearTimeout(flushTimer);
        flushTimer = null;
      }
      buffer = [];
    };
  }, [enabled, moduleEnabled, module, topicsKey, prefixKey, debounceMs, subscribe]);
}
