import { act, renderHook } from '@testing-library/react';
import type { ReactNode } from 'react';
import { createElement } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { RealtimeProvider } from '../../context/RealtimeContext';
import type { ConditionalFetchResult } from '../api';
import { eventStreamManager } from '../eventStream';
import { useConditionalPoll } from '../polling';
import * as realtimeApi from '../realtimeApi';

class MockGlobalEventSource {
  static instances: MockGlobalEventSource[] = [];
  readyState = 0;
  onopen: ((ev: Event) => unknown) | null = null;
  onerror: ((ev: Event) => unknown) | null = null;
  private listeners = new Map<string, Set<EventListener>>();
  close = vi.fn(() => {
    this.readyState = 2;
  });

  constructor() {
    MockGlobalEventSource.instances.push(this);
  }

  addEventListener(type: string, listener: EventListener): void {
    let set = this.listeners.get(type);
    if (!set) {
      set = new Set();
      this.listeners.set(type, set);
    }
    set.add(listener);
  }

  triggerOpen(): void {
    this.readyState = 1;
    this.onopen?.(new Event('open'));
  }

  triggerError(): void {
    this.readyState = 2;
    this.onerror?.(new Event('error'));
  }

  emitEvent(type: string, payload: unknown): void {
    const set = this.listeners.get(type);
    if (!set) return;
    const msg = new MessageEvent(type, { data: JSON.stringify(payload) });
    for (const listener of set) {
      listener(msg);
    }
  }
}

function makeConfig(enabled: boolean, liveQaEnabled = true): realtimeApi.PublicRealtimeConfigView {
  return {
    enabled,
    version: 1,
    modules: {
      'realtime.live_qa': liveQaEnabled,
      'realtime.public_events': enabled,
    },
  };
}

function wrapper({ children }: { children: ReactNode }) {
  return createElement(RealtimeProvider, null, children);
}

async function flushMicrotasks() {
  for (let i = 0; i < 8; i += 1) {
    await Promise.resolve();
  }
}

describe('useConditionalPoll + SSE integration & fallback', () => {
  const originalEventSource = globalThis.EventSource;

  beforeEach(() => {
    vi.useFakeTimers();
    MockGlobalEventSource.instances = [];
    eventStreamManager.reset();
    globalThis.EventSource = MockGlobalEventSource as unknown as typeof EventSource;
    Object.defineProperty(document, 'visibilityState', {
      configurable: true,
      get: () => 'visible',
    });
    Object.defineProperty(navigator, 'onLine', {
      configurable: true,
      value: true,
    });
  });

  afterEach(() => {
    eventStreamManager.reset();
    globalThis.EventSource = originalEventSource;
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('pauses interval polling while SSE is live, fetches immediately on invalidation, and falls back to ETag polling when disconnected', async () => {
    vi.spyOn(realtimeApi, 'getPublicRealtimeConfig').mockResolvedValue(makeConfig(true, true));
    vi.spyOn(Math, 'random').mockReturnValue(0);

    const fetcher = vi
      .fn<
        (p: { etag: string | null; signal: AbortSignal }) => Promise<ConditionalFetchResult<{ count: number }>>
      >()
      .mockResolvedValueOnce({ notModified: false, etag: 'W/"1"', data: { count: 1 } })
      .mockResolvedValueOnce({ notModified: false, etag: 'W/"2"', data: { count: 2 } })
      .mockResolvedValueOnce({ notModified: true, etag: 'W/"2"' })
      .mockResolvedValue({ notModified: false, etag: 'W/"3"', data: { count: 3 } });

    const { result } = renderHook(
      () =>
        useConditionalPoll({
          fetcher,
          getIntervalMs: () => 5_000,
          jitterMs: 0,
          realtime: {
            module: 'realtime.live_qa',
            topics: ['event:e1:qa'],
            fallbackOnlyWhenRealtimeEnabled: true,
          },
        }),
      { wrapper },
    );

    await act(async () => {
      await flushMicrotasks();
    });

    expect(fetcher).toHaveBeenCalledTimes(1);
    expect(result.current.data).toEqual({ count: 1 });
    expect(MockGlobalEventSource.instances).toHaveLength(1);

    // Open SSE -> commit state -> live connection suppresses background interval timers.
    await act(async () => {
      MockGlobalEventSource.instances[0].triggerOpen();
      await flushMicrotasks();
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(20_000);
      await flushMicrotasks();
    });
    expect(fetcher).toHaveBeenCalledTimes(1);

    // Server emits SSE invalidate -> after 250ms debounce, triggers immediate conditional fetch with ETag.
    await act(async () => {
      MockGlobalEventSource.instances[0].emitEvent('invalidate', {
        event_id: 'ev-1',
        topic: 'event:e1:qa',
        module: 'realtime.live_qa',
        version: 10,
        timestamp: '2026-12-15T10:15:00Z',
      });
      await vi.advanceTimersByTimeAsync(300);
      await flushMicrotasks();
    });
    expect(fetcher).toHaveBeenCalledTimes(2);
    expect(fetcher.mock.calls[1][0].etag).toBe('W/"1"');
    expect(result.current.data).toEqual({ count: 2 });

    // SSE disconnects -> flush state/configFetcher so fallback timer schedules -> advance 5s and honor 304 Not Modified.
    await act(async () => {
      MockGlobalEventSource.instances[0].triggerError();
      await flushMicrotasks();
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(5_000);
      await flushMicrotasks();
    });
    expect(fetcher).toHaveBeenCalledTimes(3);
    expect(fetcher.mock.calls[2][0].etag).toBe('W/"2"');
    // Unchanged reference preserved after 304.
    expect(result.current.data).toEqual({ count: 2 });

    // SSE recovers -> emits reconnected resync and fetches fresh snapshot.
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1_500);
      await flushMicrotasks();
    });
    expect(MockGlobalEventSource.instances.length).toBeGreaterThanOrEqual(2);
    await act(async () => {
      const latest = MockGlobalEventSource.instances[MockGlobalEventSource.instances.length - 1];
      latest.triggerOpen();
      await flushMicrotasks();
    });
    expect(result.current.data).toEqual({ count: 3 });
  });

  it('does not schedule background polling timers when module is disabled and fallbackOnlyWhenRealtimeEnabled=true', async () => {
    vi.spyOn(realtimeApi, 'getPublicRealtimeConfig').mockResolvedValue(makeConfig(false, false));

    const fetcher = vi.fn(async () => ({
      notModified: false as const,
      etag: 'W/"1"',
      data: { count: 1 },
    }));

    renderHook(
      () =>
        useConditionalPoll({
          fetcher,
          getIntervalMs: () => 3_000,
          jitterMs: 0,
          realtime: {
            module: 'realtime.live_qa',
            topics: ['event:e1:qa'],
            fallbackOnlyWhenRealtimeEnabled: true,
          },
        }),
      { wrapper },
    );

    await act(async () => {
      await flushMicrotasks();
      await vi.advanceTimersByTimeAsync(15_000);
    });

    // Only the initial load ran; zero extra fallback timers fired because realtime is explicitly off.
    expect(fetcher).toHaveBeenCalledTimes(1);
    expect(MockGlobalEventSource.instances).toHaveLength(0);
  });
});
