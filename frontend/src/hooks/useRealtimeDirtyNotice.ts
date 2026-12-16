import { useCallback, useEffect, useRef, useState } from 'react';
import { useEventStream } from './useEventStream';
import type { RealtimeModuleKey, RealtimeWireEvent } from '../lib/realtimeApi';

export interface UseRealtimeDirtyNoticeOptions {
  module: RealtimeModuleKey;
  topics: string[];
  prefixTopics?: string[];
  enabled?: boolean;
  isDirty: boolean;
  onCleanUpdate: () => void | Promise<void>;
}

export interface UseRealtimeDirtyNoticeResult {
  hasRemoteUpdate: boolean;
  lastRemoteEvent: RealtimeWireEvent | null;
  dismiss: () => void;
  markSynced: () => void;
  syncNow: (reloadFn?: () => void | Promise<void>) => Promise<void>;
}

export function useRealtimeDirtyNotice({
  module,
  topics,
  prefixTopics,
  enabled = true,
  isDirty,
  onCleanUpdate,
}: UseRealtimeDirtyNoticeOptions): UseRealtimeDirtyNoticeResult {
  const [hasRemoteUpdate, setHasRemoteUpdate] = useState(false);
  const [lastRemoteEvent, setLastRemoteEvent] = useState<RealtimeWireEvent | null>(null);
  const isDirtyRef = useRef(isDirty);
  const onCleanUpdateRef = useRef(onCleanUpdate);

  useEffect(() => {
    isDirtyRef.current = isDirty;
  }, [isDirty]);

  useEffect(() => {
    onCleanUpdateRef.current = onCleanUpdate;
  }, [onCleanUpdate]);

  const handleEvents = useCallback((events: RealtimeWireEvent[]) => {
    if (isDirtyRef.current) {
      setHasRemoteUpdate(true);
      setLastRemoteEvent(events[events.length - 1] ?? null);
      return;
    }
    void onCleanUpdateRef.current();
  }, []);

  const handleResync = useCallback(() => {
    if (isDirtyRef.current) {
      setHasRemoteUpdate(true);
      return;
    }
    void onCleanUpdateRef.current();
  }, []);

  useEventStream({
    module,
    topics,
    prefixTopics,
    enabled,
    onEvent: handleEvents,
    onResync: handleResync,
  });

  const dismiss = useCallback(() => {
    setHasRemoteUpdate(false);
  }, []);

  const markSynced = useCallback(() => {
    setHasRemoteUpdate(false);
    setLastRemoteEvent(null);
  }, []);

  const syncNow = useCallback(async (reloadFn?: () => void | Promise<void>) => {
    const fn = reloadFn ?? onCleanUpdateRef.current;
    await fn();
    setHasRemoteUpdate(false);
    setLastRemoteEvent(null);
  }, []);

  return {
    hasRemoteUpdate,
    lastRemoteEvent,
    dismiss,
    markSynced,
    syncNow,
  };
}
