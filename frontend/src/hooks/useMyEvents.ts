import { useCallback, useEffect, useRef, useState } from 'react';
import { useEventStream } from './useEventStream';
import { apiFetch } from '../lib/api';
import { getFriendlyErrorMessage } from '../lib/errors';
import { buildMyEvents, type MyEvent } from '../lib/myEvents';
import type { ListResponse, RegistrationView, SpeakerSubmissionView } from '../types/api';

const PAGE_SIZE = 100;
/** Upper bound on pages fetched per list (1000 rows), so a runaway list cannot loop forever. */
export const MAX_PAGES = 10;

async function fetchAllPages<T>(path: string, signal: AbortSignal): Promise<{ items: T[]; truncated: boolean }> {
  const items: T[] = [];
  let page = 1;
  for (;;) {
    const response = await apiFetch<ListResponse<T>>(path, {
      query: { sort: 'event_starts_at', page, page_size: PAGE_SIZE },
      signal,
    });
    items.push(...response.data);
    const totalPages = response.meta?.total_pages ?? 1;
    if (page >= totalPages) return { items, truncated: false };
    if (page >= MAX_PAGES) return { items, truncated: true };
    page += 1;
  }
}

export interface UseMyEvents {
  entries: MyEvent[];
  loading: boolean;
  error: string | null;
  /** True when a list was longer than the page limit and only the first rows were loaded. */
  truncated: boolean;
  /** Time of the last successful load; the Upcoming/Past split is computed against it. */
  loadedAt: number;
  reload: (silent?: boolean) => Promise<void>;
}

/** Loads the member's attendee registrations and speaker submissions and groups them by event. */
export function useMyEvents(): UseMyEvents {
  const [entries, setEntries] = useState<MyEvent[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [truncated, setTruncated] = useState(false);
  const [loadedAt, setLoadedAt] = useState(() => Date.now());
  const seqRef = useRef(0);
  const controllerRef = useRef<AbortController | null>(null);
  const hasLoadedRef = useRef(false);

  const reload = useCallback(async (silent = false) => {
    controllerRef.current?.abort();
    const controller = new AbortController();
    controllerRef.current = controller;
    const seq = ++seqRef.current;
    const skipSpinner = silent && hasLoadedRef.current;
    if (!skipSpinner) {
      setLoading(true);
      setError(null);
    }
    try {
      const [registrations, submissions] = await Promise.all([
        fetchAllPages<RegistrationView>('/api/v1/me/registrations', controller.signal),
        fetchAllPages<SpeakerSubmissionView>('/api/v1/me/speaker-submissions', controller.signal),
      ]);
      if (seq !== seqRef.current) return;
      setEntries(buildMyEvents(registrations.items, submissions.items));
      setTruncated(registrations.truncated || submissions.truncated);
      setLoadedAt(Date.now());
      setError(null);
      hasLoadedRef.current = true;
    } catch (err) {
      if (seq !== seqRef.current || (err instanceof DOMException && err.name === 'AbortError')) return;
      if (!skipSpinner) {
        setError(getFriendlyErrorMessage(err));
      }
    } finally {
      if (seq === seqRef.current && !skipSpinner) setLoading(false);
    }
  }, []);

  useEffect(() => {
    void Promise.resolve().then(() => reload());
    return () => {
      seqRef.current += 1;
      controllerRef.current?.abort();
    };
  }, [reload]);

  useEventStream({
    module: 'realtime.attendee_registration',
    topics: ['me:registrations', 'me:tickets'],
    onEvent: () => void reload(true),
    onResync: () => void reload(true),
  });

  useEventStream({
    module: 'realtime.speaker_proposals',
    topics: ['me:submissions'],
    onEvent: () => void reload(true),
    onResync: () => void reload(true),
  });

  useEventStream({
    module: 'realtime.public_events',
    topics: ['public:events'],
    onEvent: () => void reload(true),
    onResync: () => void reload(true),
  });

  return { entries, loading, error, truncated, loadedAt, reload };
}
