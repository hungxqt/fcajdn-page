import { createElement } from 'react';
import { act, cleanup, render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import * as RealtimeCtx from '@/context/RealtimeContext';
import { useEventStreamSubscriptions } from '@/hooks/useEventStream';
import type { StreamSubscriptionSpec } from '@/lib/eventStream';
import { DISABLED_REALTIME_CONFIG, REALTIME_MODULE_KEYS } from '@/lib/realtimeApi';
import { RefreshCoordinator } from '@/lib/refreshCoordinator';

function createDeferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

describe('RefreshCoordinator', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('aborts active silent refresh on beginNormal, keeps isLatestNormal isolated, and runs deferred catch-up once', async () => {
    const coord = new RefreshCoordinator();
    const events: string[] = [];

    const s1Deferred = createDeferred<string>();
    let s1CurrentAfterNormal = true;
    coord.requestSilent(async (h) => {
      events.push('silent1:start');
      await s1Deferred.promise;
      s1CurrentAfterNormal = h.isCurrent();
      events.push(`silent1:end:${s1CurrentAfterNormal}`);
    });
    expect(events).toEqual(['silent1:start']);

    // Starting a normal load aborts active silent refresh and advances generation/normalSeq.
    const n1 = coord.beginNormal();
    expect(s1CurrentAfterNormal).toBe(true); // Before resolve check
    s1Deferred.resolve('stale');
    await Promise.resolve();
    expect(s1CurrentAfterNormal).toBe(false);

    // Silent requests arriving while normal load is in flight defer instead of racing.
    let catchUpRuns = 0;
    coord.requestSilent(async (h) => {
      catchUpRuns += 1;
      events.push(`catchup:${h.gen}`);
    });
    coord.requestSilent(async (h) => {
      catchUpRuns += 1;
      events.push(`catchup2:${h.gen}`);
    });
    expect(catchUpRuns).toBe(0);
    expect(n1.isLatestNormal()).toBe(true);

    n1.finish();
    await Promise.resolve();
    await Promise.resolve();

    expect(catchUpRuns).toBe(1);
    expect(events).toEqual(['silent1:start', 'silent1:end:false', `catchup2:${n1.gen}`]);
  });

  it('invalidates stale background GETs across runMutation and supports resetDisposed for StrictMode', async () => {
    const coord = new RefreshCoordinator();
    const s1Deferred = createDeferred<void>();
    let s1Current = true;
    let s1Aborted = false;

    coord.requestSilent(async (h) => {
      h.signal.addEventListener('abort', () => {
        s1Aborted = true;
      });
      await s1Deferred.promise;
      s1Current = h.isCurrent();
    });

    const mDeferred = createDeferred<void>();
    let catchUpDuringMutation = 0;
    const mutationPromise = coord.runMutation(async () => {
      coord.requestSilent(() => {
        catchUpDuringMutation += 1;
      });
      expect(catchUpDuringMutation).toBe(0);
      await mDeferred.promise;
    });

    expect(s1Aborted).toBe(true);
    s1Deferred.resolve();
    await Promise.resolve();
    expect(s1Current).toBe(false);

    mDeferred.resolve();
    await mutationPromise;
    await Promise.resolve();
    await Promise.resolve();
    expect(catchUpDuringMutation).toBe(1);

    // StrictMode cycle: dispose -> resetDisposed restores active operation.
    coord.dispose();
    let ranWhileDisposed = false;
    coord.requestSilent(() => {
      ranWhileDisposed = true;
    });
    expect(ranWhileDisposed).toBe(false);

    coord.resetDisposed();
    let ranAfterReset = false;
    coord.requestSilent(() => {
      ranAfterReset = true;
    });
    expect(ranAfterReset).toBe(true);
  });
});

describe('useEventStreamSubscriptions', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    cleanup();
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('coalesces cross-module invalidations and synchronous onResync callbacks into single triggers', () => {
    const activeSubs = new Set<StreamSubscriptionSpec>();
    const allModules = Object.fromEntries(REALTIME_MODULE_KEYS.map((k) => [k, true]));
    vi.spyOn(RealtimeCtx, 'useRealtime').mockReturnValue({
      config: { ...DISABLED_REALTIME_CONFIG, enabled: true, modules: allModules },
      status: 'live',
      configLoaded: true,
      isModuleEnabled: () => true,
      subscribe: (spec) => {
        activeSubs.add(spec);
        return () => {
          activeSubs.delete(spec);
        };
      },
      applyServerConfig: vi.fn(),
      refreshConfig: vi.fn(async () => DISABLED_REALTIME_CONFIG),
    });

    const onEvent = vi.fn();
    const onResync = vi.fn();

    function Harness() {
      useEventStreamSubscriptions({
        subscriptions: [
          { module: 'realtime.review_queue', topics: ['event:e1:registrations'] },
          { module: 'realtime.event_details', topics: ['event:e1:detail'] },
          { module: 'realtime.checkin', topics: ['event:e1:checkins'] },
        ],
        debounceMs: 250,
        onEvent,
        onResync,
      });
      return null;
    }

    render(createElement(Harness));
    expect(activeSubs.size).toBe(3);

    const subs = Array.from(activeSubs);
    act(() => {
      subs[0].onInvalidate({
        event_id: '1',
        topic: 'event:e1:registrations',
        module: 'realtime.review_queue',
        version: 1,
        timestamp: '2026-12-16T00:00:00Z',
      });
      subs[1].onInvalidate({
        event_id: '2',
        topic: 'event:e1:detail',
        module: 'realtime.event_details',
        version: 2,
        timestamp: '2026-12-16T00:00:00Z',
      });
    });

    expect(onEvent).not.toHaveBeenCalled();
    act(() => {
      vi.advanceTimersByTime(250);
    });
    expect(onEvent).toHaveBeenCalledTimes(1);
    expect(onEvent.mock.calls[0][0]).toHaveLength(2);

    // Synchronous dispatchResync across all 3 module subscriptions must emit at most one resync call
    // and clear any buffered invalidation timer.
    act(() => {
      subs[2].onInvalidate({
        event_id: '3',
        topic: 'event:e1:checkins',
        module: 'realtime.checkin',
        version: 3,
        timestamp: '2026-12-16T00:00:01Z',
      });
      for (const s of subs) {
        s.onResync?.({ reason: 'lagged', latest_version: 3 });
      }
    });
    expect(onResync).toHaveBeenCalledTimes(1);
    act(() => {
      vi.advanceTimersByTime(300);
    });
    expect(onEvent).toHaveBeenCalledTimes(1);
  });
});
