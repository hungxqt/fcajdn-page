import { useCallback, useEffect, useRef, useState } from 'react';

export interface RateLimitCooldownState {
  remainingSeconds: number;
  isCoolingDown: boolean;
  startCooldown: (seconds: number) => void;
  clearCooldown: () => void;
}

/**
 * Wall-clock countdown hook for HTTP 429 `Retry-After` cooldowns.
 * Disables form submissions during server-prescribed waits without auto-resubmitting when expired.
 */
export function useRateLimitCooldown(): RateLimitCooldownState {
  const [remainingSeconds, setRemainingSeconds] = useState(0);
  const deadlineRef = useRef<number | null>(null);
  const timerRef = useRef<number | null>(null);

  const stopTimer = useCallback(() => {
    if (timerRef.current !== null) {
      window.clearInterval(timerRef.current);
      timerRef.current = null;
    }
  }, []);

  const syncRemaining = useCallback(() => {
    const deadline = deadlineRef.current;
    if (deadline === null) {
      setRemainingSeconds(0);
      stopTimer();
      return;
    }
    const left = Math.max(0, Math.ceil((deadline - Date.now()) / 1000));
    setRemainingSeconds(left);
    if (left <= 0) {
      deadlineRef.current = null;
      stopTimer();
    }
  }, [stopTimer]);

  const clearCooldown = useCallback(() => {
    deadlineRef.current = null;
    stopTimer();
    setRemainingSeconds(0);
  }, [stopTimer]);

  const startCooldown = useCallback(
    (seconds: number) => {
      const normalized = Math.max(1, Math.ceil(seconds));
      deadlineRef.current = Date.now() + normalized * 1000;
      setRemainingSeconds(normalized);
      stopTimer();
      timerRef.current = window.setInterval(syncRemaining, 250);
    },
    [stopTimer, syncRemaining],
  );

  useEffect(() => {
    return () => {
      stopTimer();
    };
  }, [stopTimer]);

  return {
    remainingSeconds,
    isCoolingDown: remainingSeconds > 0,
    startCooldown,
    clearCooldown,
  };
}
