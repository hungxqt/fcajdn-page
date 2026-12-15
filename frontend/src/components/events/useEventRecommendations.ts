import { useCallback, useEffect, useState } from 'react';
import { useEventStream } from '@/hooks/useEventStream';
import { getEventRecommendations } from '@/lib/api';
import type { EventRecommendationsResponse, UserView } from '@/types/api';

export function useEventRecommendations(user: UserView | null, limit: number, enabled: boolean) {
  const key = JSON.stringify([user?.id, user?.personalization_enabled, user?.technical_interests, limit]);
  const [result, setResult] = useState<{ key: string; response: EventRecommendationsResponse | null } | null>(null);

  const loadRecommendations = useCallback(
    (signal?: AbortSignal) =>
      getEventRecommendations({ limit }, signal).then(
        (response) => {
          if (!signal?.aborted) setResult({ key, response });
        },
        (err: unknown) => {
          if (err instanceof DOMException && err.name === 'AbortError') return;
          if (!signal?.aborted) {
            setResult((prev) => (prev?.key === key ? prev : { key, response: null }));
          }
        },
      ),
    [key, limit],
  );

  useEffect(() => {
    if (!enabled) return;
    const controller = new AbortController();
    void loadRecommendations(controller.signal);
    return () => controller.abort();
  }, [enabled, loadRecommendations]);

  useEventStream({
    module: 'realtime.public_events',
    topics: ['public:events'],
    enabled,
    onEvent: () => void loadRecommendations(),
    onResync: () => void loadRecommendations(),
  });

  useEventStream({
    module: 'realtime.community',
    topics: ['me:profile'],
    enabled: enabled && Boolean(user),
    onEvent: () => void loadRecommendations(),
    onResync: () => void loadRecommendations(),
  });

  return enabled && result?.key === key && Array.isArray(result.response?.data) ? result.response : null;
}
