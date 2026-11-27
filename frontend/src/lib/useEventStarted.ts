import { useCallback, useSyncExternalStore } from 'react';

const MAX_TIMER_DELAY_MS = 2_147_483_647;

/** Observe the event start without polling or fetching new event data. */
export function useEventStarted(startsAt?: string): boolean {
  const startsMs = startsAt ? Date.parse(startsAt) : Number.NaN;
  const subscribe = useCallback((notify: () => void) => {
    if (!Number.isFinite(startsMs)) return () => undefined;
    let timer: number | undefined;

    const schedule = () => {
      window.clearTimeout(timer);
      const remaining = startsMs - Date.now();
      if (remaining > 0) timer = window.setTimeout(update, Math.min(remaining, MAX_TIMER_DELAY_MS));
    };
    const update = () => {
      notify();
      schedule();
    };
    const onVisible = () => {
      if (document.visibilityState !== 'hidden') update();
    };

    schedule();
    document.addEventListener('visibilitychange', onVisible);
    return () => {
      window.clearTimeout(timer);
      document.removeEventListener('visibilitychange', onVisible);
    };
  }, [startsMs]);

  return useSyncExternalStore(subscribe, () => Date.now() >= startsMs);
}
