import { useEffect, useState } from 'react';
import { getEventRecommendations } from '@/lib/api';
import type { EventRecommendationsResponse, UserView } from '@/types/api';

export function useEventRecommendations(user: UserView | null, limit: number, enabled: boolean) {
  const key = JSON.stringify([user?.id, user?.personalization_enabled, user?.technical_interests, limit]);
  const [result, setResult] = useState<{ key: string; response: EventRecommendationsResponse | null } | null>(null);

  useEffect(() => {
    if (!enabled) return;
    const controller = new AbortController();
    void getEventRecommendations({ limit }, controller.signal).then(
      (response) => {
        if (!controller.signal.aborted) setResult({ key, response });
      },
      () => {
        if (!controller.signal.aborted) setResult({ key, response: null });
      },
    );
    return () => controller.abort();
  }, [enabled, key, limit]);

  return enabled && result?.key === key && Array.isArray(result.response?.data) ? result.response : null;
}
