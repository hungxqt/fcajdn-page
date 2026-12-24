import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { applyBootstrapIdentity } from '../accountContext';
import { buildEventStreamUrl, EventStreamManager, type EventSourceLike } from '../eventStream';
import {
  DISABLED_REALTIME_CONFIG,
  REALTIME_MODULE_KEYS,
  type PublicRealtimeConfigView,
} from '../realtimeApi';

class MockEventSource implements EventSourceLike {
  readyState = 0;
  onopen: ((ev: Event) => unknown) | null = null;
  onerror: ((ev: Event) => unknown) | null = null;
  private listeners = new Map<string, Set<EventListener>>();
  close = vi.fn(() => {
    this.readyState = 2;
  });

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

function enabledConfig(
  overrides: Partial<Record<string, boolean>> = {},
  version = 1,
): PublicRealtimeConfigView {
  const modules = Object.fromEntries(
    REALTIME_MODULE_KEYS.map((key) => [key, overrides[key] ?? true]),
  );
  return {
    enabled: true,
    modules,
    version,
  };
}

describe('EventStreamManager', () => {
  const originalVisibility = Object.getOwnPropertyDescriptor(document, 'visibilityState');

  beforeEach(() => {
    vi.useFakeTimers();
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
    vi.useRealTimers();
    vi.restoreAllMocks();
    if (originalVisibility) {
      Object.defineProperty(document, 'visibilityState', originalVisibility);
    }
  });

  it('shares one EventSource across subscribers, deduplicates StrictMode remounts, and closes after grace window', () => {
    const sources: MockEventSource[] = [];
    const manager = new EventStreamManager({
      sourceFactory: () => {
        const s = new MockEventSource();
        sources.push(s);
        return s;
      },
      configFetcher: async () => enabledConfig(),
    });

    manager.applyConfig(enabledConfig());
    manager.setAuthKey('authenticated:u1:unlocked');

    const cb1 = vi.fn();
    const cb2 = vi.fn();

    const unsub1 = manager.subscribe({
      module: 'realtime.public_events',
      topics: ['public:events'],
      onInvalidate: cb1,
    });
    expect(sources).toHaveLength(1);
    sources[0].triggerOpen();
    expect(manager.getSnapshot().status).toBe('live');

    // Simulate React StrictMode quick unmount -> immediate remount within 150ms grace window.
    unsub1();
    vi.advanceTimersByTime(50);
    const unsub1Remount = manager.subscribe({
      module: 'realtime.public_events',
      topics: ['public:events'],
      onInvalidate: cb1,
    });
    const unsub2 = manager.subscribe({
      module: 'realtime.event_details',
      topics: ['event:e1:detail'],
      prefixTopics: ['event:e1:'],
      onInvalidate: cb2,
    });

    vi.advanceTimersByTime(200);
    expect(sources).toHaveLength(1);
    expect(sources[0].close).not.toHaveBeenCalled();

    sources[0].emitEvent('invalidate', {
      event_id: 'ev-1',
      topic: 'public:events',
      module: 'realtime.public_events',
      version: 10,
      timestamp: '2026-12-15T10:00:00Z',
    });
    sources[0].emitEvent('invalidate', {
      event_id: 'ev-2',
      topic: 'event:e1:schedule',
      module: 'realtime.event_details',
      version: 11,
      timestamp: '2026-12-15T10:00:01Z',
    });

    expect(cb1).toHaveBeenCalledTimes(1);
    expect(cb2).toHaveBeenCalledTimes(1);

    // Unsubscribe all -> closes after 150ms grace delay.
    unsub1Remount();
    unsub2();
    expect(sources[0].close).not.toHaveBeenCalled();
    vi.advanceTimersByTime(160);
    expect(sources[0].close).toHaveBeenCalledTimes(1);
    expect(manager.getSnapshot().status).toBe('disabled');

    manager.reset();
  });

  it('stops delivering events for disabled modules and triggers module_enabled resync on re-enable', () => {
    const sources: MockEventSource[] = [];
    const manager = new EventStreamManager({
      sourceFactory: () => {
        const s = new MockEventSource();
        sources.push(s);
        return s;
      },
      configFetcher: async () => enabledConfig({}, 1),
    });

    manager.applyConfig(enabledConfig({ 'realtime.live_qa': false }, 1));
    manager.setAuthKey('guest');

    const onInvalidate = vi.fn();
    const onResync = vi.fn();
    manager.subscribe({
      module: 'realtime.live_qa',
      topics: ['event:e1:qa'],
      onInvalidate,
      onResync,
    });
    sources[0].triggerOpen();

    // Even if an unexpected wire event arrives while module flag is off, ignore it.
    sources[0].emitEvent('invalidate', {
      event_id: 'ev-qa-1',
      topic: 'event:e1:qa',
      module: 'realtime.live_qa',
      version: 20,
      timestamp: '2026-12-15T10:05:00Z',
    });
    expect(onInvalidate).not.toHaveBeenCalled();

    // Admin re-enables module via `config_changed` frame -> triggers module_enabled resync.
    sources[0].emitEvent('config_changed', enabledConfig({ 'realtime.live_qa': true }, 2));
    expect(onResync).toHaveBeenCalledWith({ reason: 'module_enabled' });

    sources[0].emitEvent('invalidate', {
      event_id: 'ev-qa-2',
      topic: 'event:e1:qa',
      module: 'realtime.live_qa',
      version: 21,
      timestamp: '2026-12-15T10:05:05Z',
    });
    expect(onInvalidate).toHaveBeenCalledTimes(1);

    // Global kill switch via `config_changed` closes SSE cleanly and stops reconnects.
    sources[0].emitEvent('config_changed', {
      enabled: false,
      modules: Object.fromEntries(REALTIME_MODULE_KEYS.map((k) => [k, false])),
      version: 3,
    });
    expect(sources[0].close).toHaveBeenCalledTimes(1);
    expect(manager.getSnapshot().status).toBe('disabled');

    manager.reset();
  });

  it('reconnects with exponential backoff, halts on server disable, and emits reconnected resync', async () => {
    const sources: MockEventSource[] = [];
    const configFetcher = vi.fn(async () => enabledConfig({}, 1));
    const manager = new EventStreamManager({
      sourceFactory: () => {
        const s = new MockEventSource();
        sources.push(s);
        return s;
      },
      configFetcher,
    });

    manager.applyConfig(enabledConfig({}, 1));
    manager.setAuthKey('authenticated:u1:unlocked');
    const onResync = vi.fn();

    manager.subscribe({
      module: 'realtime.public_events',
      topics: ['public:events'],
      onInvalidate: vi.fn(),
      onResync,
    });
    expect(sources).toHaveLength(1);
    sources[0].triggerOpen();

    // First disconnect triggers 1s + <=500ms jitter backoff.
    vi.spyOn(Math, 'random').mockReturnValue(0);
    sources[0].triggerError();
    await Promise.resolve();
    await Promise.resolve();
    expect(manager.getSnapshot().status).toBe('reconnecting');

    vi.advanceTimersByTime(999);
    expect(sources).toHaveLength(1);
    vi.advanceTimersByTime(2);
    expect(sources).toHaveLength(2);

    // Second disconnect escalates to 2s backoff before succeeding.
    sources[1].triggerError();
    await Promise.resolve();
    await Promise.resolve();
    vi.advanceTimersByTime(1999);
    expect(sources).toHaveLength(2);
    vi.advanceTimersByTime(2);
    expect(sources).toHaveLength(3);

    sources[2].triggerOpen();
    expect(manager.getSnapshot().status).toBe('live');
    expect(onResync).toHaveBeenCalledWith({ reason: 'reconnected' });

    // If next disconnect observes global switch off (e.g. 503 on SSE), no reconnect timer runs.
    configFetcher.mockResolvedValueOnce(DISABLED_REALTIME_CONFIG);
    sources[2].triggerError();
    await Promise.resolve();
    await Promise.resolve();
    expect(manager.getSnapshot().status).toBe('disabled');
    vi.advanceTimersByTime(60_000);
    expect(sources).toHaveLength(3);

    manager.reset();
  });

  it('pauses on hidden tab, resumes on visible, handles auth switches, and removes listeners on reset', () => {
    const sources: MockEventSource[] = [];
    const manager = new EventStreamManager({
      sourceFactory: () => {
        const s = new MockEventSource();
        sources.push(s);
        return s;
      },
      configFetcher: async () => enabledConfig({}, 1),
    });

    let visState: DocumentVisibilityState = 'visible';
    Object.defineProperty(document, 'visibilityState', {
      configurable: true,
      get: () => visState,
    });

    manager.applyConfig(enabledConfig({}, 1));
    manager.setAuthKey('authenticated:u1:unlocked');
    const onResync = vi.fn();

    manager.subscribe({
      module: 'realtime.attendee_registration',
      topics: ['me:registrations'],
      onInvalidate: vi.fn(),
      onResync,
    });
    sources[0].triggerOpen();

    // Hide tab -> after 5000ms grace period, SSE closes and status becomes paused.
    visState = 'hidden';
    document.dispatchEvent(new Event('visibilitychange'));
    vi.advanceTimersByTime(4900);
    expect(sources[0].close).not.toHaveBeenCalled();
    vi.advanceTimersByTime(200);
    expect(sources[0].close).toHaveBeenCalledTimes(1);
    expect(manager.getSnapshot().status).toBe('paused');

    // Return to tab -> reconnects and resyncs upon open.
    visState = 'visible';
    document.dispatchEvent(new Event('visibilitychange'));
    expect(sources).toHaveLength(2);
    sources[1].triggerOpen();
    expect(onResync).toHaveBeenCalledWith({ reason: 'reconnected' });

    // Auth switch (logout / different session) tears down previous stream immediately and rebinds.
    manager.setAuthKey('unauthenticated:guest:unlocked');
    expect(sources[1].close).toHaveBeenCalledTimes(1);
    expect(sources).toHaveLength(3);

    // Offline -> online transition.
    window.dispatchEvent(new Event('offline'));
    expect(manager.getSnapshot().status).toBe('offline');
    window.dispatchEvent(new Event('online'));
    expect(sources).toHaveLength(4);

    // Reset cleans up active streams and removes listeners (no memory/listener leaks).
    const removeSpy = vi.spyOn(document, 'removeEventListener');
    manager.reset();
    expect(removeSpy).toHaveBeenCalledWith('visibilitychange', expect.any(Function));
  });

  it('MA-T3-10: carries the tab identity in the stream URL and rebuilds it on reconnect', () => {
    const urls: string[] = [];
    const sources: MockEventSource[] = [];
    const manager = new EventStreamManager({
      sourceFactory: (url) => {
        urls.push(url);
        const s = new MockEventSource();
        sources.push(s);
        return s;
      },
      configFetcher: async () => enabledConfig({}, 1),
    });
    const pid = '0b2f8a6e-5a43-4c8e-9a51-0f4c2a7d1e01';

    // No identity known yet (no provider): the plain endpoint, as before.
    expect(buildEventStreamUrl()).toBe('/api/v1/events/stream');
    applyBootstrapIdentity(pid);
    manager.applyConfig(enabledConfig({}, 1));
    manager.setAuthKey(`authenticated:${pid}:unlocked:${pid}`);
    manager.subscribe({ module: 'realtime.public_events', topics: ['public:events'], onInvalidate: vi.fn() });
    expect(urls[0]).toBe(`/api/v1/events/stream?account_context=${pid}`);

    // The identity changes in place: the next connection uses the new value.
    sources[0].triggerOpen();
    applyBootstrapIdentity('anonymous');
    manager.setAuthKey('unauthenticated:guest:unlocked:anonymous');
    expect(urls[1]).toBe('/api/v1/events/stream?account_context=anonymous');
    manager.reset();
  });

  it('suspend() keeps the stream closed until resume(), whatever else happens', () => {
    const sources: MockEventSource[] = [];
    const manager = new EventStreamManager({
      sourceFactory: () => {
        const s = new MockEventSource();
        sources.push(s);
        return s;
      },
      configFetcher: async () => enabledConfig({}, 1),
    });
    manager.applyConfig(enabledConfig({}, 1));
    manager.setAuthKey('authenticated:u1:unlocked');
    const onResync = vi.fn();
    manager.subscribe({
      module: 'realtime.public_events',
      topics: ['public:events'],
      onInvalidate: vi.fn(),
      onResync,
    });
    sources[0].triggerOpen();

    manager.suspend();
    expect(sources[0].close).toHaveBeenCalledTimes(1);
    expect(manager.getSnapshot().status).toBe('paused');
    expect(manager.isSuspended()).toBe(true);

    manager.setAuthKey('authenticated:u1:unlocked:blocked');
    window.dispatchEvent(new Event('online'));
    vi.advanceTimersByTime(60_000);
    expect(sources).toHaveLength(1);

    manager.resume();
    expect(sources).toHaveLength(2);
    sources[1].triggerOpen();
    expect(onResync).toHaveBeenCalledWith({ reason: 'reconnected' });
    manager.reset();
  });
});
