import { useCallback, useEffect, useRef, useState } from 'react';
import { useEventStreamSubscriptions } from '@/hooks/useEventStream';
import { useRefreshCoordinator } from '@/hooks/useRefreshCoordinator';
import { getEventRecommendations } from '@/lib/api';
import type { EventRecommendationsResponse, UserView } from '@/types/api';

export function useEventRecommendations(user: UserView | null, limit: number, enabled: boolean) {
  const key = JSON.stringify([user?.id, user?.personalization_enabled, user?.technical_interests, limit]);
  const [result, setResult] = useState<{ key: string; response: EventRecommendationsResponse | null } | null>(null);
  const activeKeyRef = useRef(key);
  useEffect(() => {
    activeKeyRef.current = key;
  }, [key]);

  const coordinator = useRefreshCoordinator();

  const applyResponse = useCallback((targetKey: string, response: EventRecommendationsResponse) => {
    setResult({ key: targetKey, response });
  }, []);

  const applyFailure = useCallback((targetKey: string) => {
    setResult((prev) => (prev?.key === targetKey ? prev : { key: targetKey, response: null }));
  }, []);

  useEffect(() => {
    if (!enabled) {
      coordinator.cancelSilent();
      return undefined;
    }
    const targetKey = key;
    const handle = coordinator.beginNormal();
    void getEventRecommendations({ limit }, handle.signal)
      .then((response) => {
        if (handle.isCurrent() && activeKeyRef.current === targetKey) {
          applyResponse(targetKey, response);
        }
      })
      .catch((err: unknown) => {
        if (err instanceof DOMException && err.name === 'AbortError') return;
        if (handle.isCurrent() && activeKeyRef.current === targetKey) {
          applyFailure(targetKey);
        }
      })
      .finally(() => {
        handle.finish();
      });
    return () => {
      handle.cancel();
    };
  }, [enabled, key, limit, coordinator, applyResponse, applyFailure]);

  const reloadSilent = useCallback(() => {
    if (!enabled) return;
    const targetKey = key;
    const targetLimit = limit;
    coordinator.requestSilent(async (handle) => {
      try {
        const response = await getEventRecommendations({ limit: targetLimit }, handle.signal);
        if (handle.isCurrent() && activeKeyRef.current === targetKey) {
          applyResponse(targetKey, response);
        }
      } catch (err: unknown) {
        if (err instanceof DOMException && err.name === 'AbortError') return;
      }
    });
  }, [enabled, key, limit, coordinator, applyResponse]);

  useEventStreamSubscriptions({
    subscriptions: [
      { module: 'realtime.public_events', topics: ['public:events'] },
      { module: 'realtime.community', topics: ['me:profile'], enabled: Boolean(user) },
    ],
    enabled,
    onEvent: reloadSilent,
    onResync: reloadSilent,
  });

  return enabled && result?.key === key && Array.isArray(result.response?.data) ? result.response : null;
}
