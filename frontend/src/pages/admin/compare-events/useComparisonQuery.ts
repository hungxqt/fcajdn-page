import { useEffect, useState } from 'react';
import { getFriendlyErrorMessage } from '../../../lib/errors';

// Associate the response with the exact request, even when a refresh
// repeats the same filters. Never show the last group's users while loading.
export function useComparisonQuery<T>(load: (signal: AbortSignal) => Promise<T>, delay = 0) {
  const [attempt, setAttempt] = useState(0);
  const [result, setResult] = useState<{
    load: typeof load;
    attempt: number;
    data?: T;
    error?: string;
  }>();

  useEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    const timer = window.setTimeout(async () => {
      try {
        const data = await load(signal);
        if (!signal.aborted) setResult({ load, attempt, data });
      } catch (err) {
        if (!signal.aborted) setResult({ load, attempt, error: getFriendlyErrorMessage(err) });
      }
    }, delay);
    return () => {
      window.clearTimeout(timer);
      controller.abort();
    };
  }, [load, attempt, delay]);

  const current = result?.load === load && result.attempt === attempt ? result : undefined;
  return {
    data: current?.data,
    error: current?.error,
    loading: !current,
    refresh: () => setAttempt((value) => value + 1),
  };
}
