import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ConditionalFetchResult } from '../api';
import { computeBackoffInterval, useConditionalPoll } from '../polling';

type MockSnapshot = { items: string[]; recommended_poll_interval_ms: number };

async function flushMicrotasks() {
  for (let i = 0; i < 6; i += 1) {
    await Promise.resolve();
  }
}

class MockIntersectionObserver {
  static instances: MockIntersectionObserver[] = [];
  private readonly callback: IntersectionObserverCallback;

  constructor(cb: IntersectionObserverCallback) {
    this.callback = cb;
    MockIntersectionObserver.instances.push(this);
  }

  observe = vi.fn();
  unobserve = vi.fn();
  disconnect = vi.fn();

  trigger(isIntersecting: boolean) {
    this.callback(
      [{ isIntersecting } as IntersectionObserverEntry],
      this as unknown as IntersectionObserver,
    );
  }
}

describe('useConditionalPoll', () => {
  const originalVisibility = Object.getOwnPropertyDescriptor(document, 'visibilityState');
  const originalIO = globalThis.IntersectionObserver;

  beforeEach(() => {
    vi.useFakeTimers();
    MockIntersectionObserver.instances = [];
    Object.defineProperty(document, 'visibilityState', {
      configurable: true,
      get: () => 'visible',
    });
    Object.defineProperty(navigator, 'onLine', {
      configurable: true,
      value: true,
    });
    globalThis.IntersectionObserver =
      MockIntersectionObserver as unknown as typeof IntersectionObserver;
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
    if (originalVisibility) {
      Object.defineProperty(document, 'visibilityState', originalVisibility);
    }
    globalThis.IntersectionObserver = originalIO;
  });

  it('sends If-None-Match on subsequent ticks and preserves snapshot on 304', async () => {
    const initialData: MockSnapshot = { items: ['Poll A'], recommended_poll_interval_ms: 4_000 };
    const fetcher = vi
      .fn<
        (p: { etag: string | null; signal: AbortSignal }) => Promise<ConditionalFetchResult<MockSnapshot>>
      >()
      .mockResolvedValueOnce({ notModified: false, etag: 'W/"etag-1"', data: initialData })
      .mockResolvedValue({ notModified: true, etag: 'W/"etag-1"' });

    const { result } = renderHook(() =>
      useConditionalPoll({
        fetcher,
        getIntervalMs: (d) => d?.recommended_poll_interval_ms ?? 20_000,
        jitterMs: 0,
      }),
    );

    await act(async () => {
      await flushMicrotasks();
    });

    expect(fetcher).toHaveBeenCalledTimes(1);
    expect(fetcher.mock.calls[0][0].etag).toBeNull();
    expect(result.current.data).toBe(initialData);

    await act(async () => {
      await vi.advanceTimersByTimeAsync(4_000);
    });

    expect(fetcher).toHaveBeenCalledTimes(2);
    expect(fetcher.mock.calls[1][0].etag).toBe('W/"etag-1"');
    // Same exact object reference preserved on 304
    expect(result.current.data).toBe(initialData);
  });

  it('adapts polling interval from 4s active to 20s idle when polls close', async () => {
    const activeData: MockSnapshot = { items: ['Open'], recommended_poll_interval_ms: 4_000 };
    const idleData: MockSnapshot = { items: ['Closed'], recommended_poll_interval_ms: 20_000 };
    const fetcher = vi
      .fn<
        (p: { etag: string | null; signal: AbortSignal }) => Promise<ConditionalFetchResult<MockSnapshot>>
      >()
      .mockResolvedValueOnce({ notModified: false, etag: 'W/"1"', data: activeData })
      .mockResolvedValueOnce({ notModified: false, etag: 'W/"2"', data: idleData })
      .mockResolvedValue({ notModified: true, etag: 'W/"2"' });

    renderHook(() =>
      useConditionalPoll({
        fetcher,
        getIntervalMs: (d) => d?.recommended_poll_interval_ms ?? 20_000,
        jitterMs: 0,
      }),
    );

    await act(async () => {
      await flushMicrotasks();
    });
    expect(fetcher).toHaveBeenCalledTimes(1);

    await act(async () => {
      await vi.advanceTimersByTimeAsync(4_000);
    });
    expect(fetcher).toHaveBeenCalledTimes(2);

    // At 10s, idle 20s timer must NOT have fired yet
    await act(async () => {
      await vi.advanceTimersByTimeAsync(10_000);
    });
    expect(fetcher).toHaveBeenCalledTimes(2);

    await act(async () => {
      await vi.advanceTimersByTimeAsync(10_000);
    });
    expect(fetcher).toHaveBeenCalledTimes(3);
  });

  it('pauses completely when document hidden or offscreen and refreshes immediately on return', async () => {
    const el = document.createElement('section');
    const ref = { current: el };
    let visibility: DocumentVisibilityState = 'visible';
    Object.defineProperty(document, 'visibilityState', {
      configurable: true,
      get: () => visibility,
    });

    const fetcher = vi.fn().mockResolvedValue({
      notModified: false,
      etag: 'W/"v1"',
      data: { items: ['Poll'], recommended_poll_interval_ms: 4_000 },
    });

    renderHook(() =>
      useConditionalPoll({
        fetcher,
        getIntervalMs: () => 4_000,
        jitterMs: 0,
        elementRef: ref,
      }),
    );

    await act(async () => {
      await flushMicrotasks();
    });
    expect(fetcher).toHaveBeenCalledTimes(1);

    // Tab hidden -> zero timers run
    visibility = 'hidden';
    act(() => {
      document.dispatchEvent(new Event('visibilitychange'));
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(16_000);
    });
    expect(fetcher).toHaveBeenCalledTimes(1);

    // Return to visible -> immediate refresh fires
    visibility = 'visible';
    await act(async () => {
      document.dispatchEvent(new Event('visibilitychange'));
      await flushMicrotasks();
    });
    expect(fetcher).toHaveBeenCalledTimes(2);

    // Offscreen via IntersectionObserver -> stops polling until back onscreen
    act(() => {
      MockIntersectionObserver.instances[0]?.trigger(false);
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(16_000);
    });
    expect(fetcher).toHaveBeenCalledTimes(2);

    await act(async () => {
      MockIntersectionObserver.instances[0]?.trigger(true);
      await flushMicrotasks();
    });
    expect(fetcher).toHaveBeenCalledTimes(3);
  });

  it('preserves existing data on transient error and follows exponential backoff schedule', async () => {
    expect(computeBackoffInterval(1)).toBe(4_000);
    expect(computeBackoffInterval(2)).toBe(8_000);
    expect(computeBackoffInterval(3)).toBe(16_000);
    expect(computeBackoffInterval(4)).toBe(30_000);
    expect(computeBackoffInterval(8)).toBe(30_000);

    const snapshot: MockSnapshot = { items: ['Cached Poll'], recommended_poll_interval_ms: 4_000 };
    const fetcher = vi
      .fn<
        (p: { etag: string | null; signal: AbortSignal }) => Promise<ConditionalFetchResult<MockSnapshot>>
      >()
      .mockResolvedValueOnce({ notModified: false, etag: 'W/"1"', data: snapshot })
      .mockRejectedValueOnce(new Error('Network down'))
      .mockResolvedValueOnce({ notModified: true, etag: 'W/"1"' });

    const { result } = renderHook(() =>
      useConditionalPoll({
        fetcher,
        getIntervalMs: () => 4_000,
        jitterMs: 0,
      }),
    );

    await act(async () => {
      await flushMicrotasks();
    });
    expect(result.current.data).toBe(snapshot);

    // Next poll throws -> retains snapshot and marks reconnecting
    await act(async () => {
      await vi.advanceTimersByTimeAsync(4_000);
      await flushMicrotasks();
    });
    expect(result.current.data).toBe(snapshot);
    expect(result.current.isReconnecting).toBe(true);
    expect(result.current.error).toBeNull();

    // Retry succeeds with 304 -> clears reconnecting banner
    await act(async () => {
      await vi.advanceTimersByTimeAsync(4_000);
      await flushMicrotasks();
    });
    expect(result.current.isReconnecting).toBe(false);
  });
});
