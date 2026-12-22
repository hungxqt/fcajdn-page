import { getCurrentAccountContext, isValidAccountContextValue } from './accountContext';
import {
  DISABLED_REALTIME_CONFIG,
  getPublicRealtimeConfig,
  type PublicRealtimeConfigView,
  type RealtimeModuleKey,
  type RealtimeResyncEvent,
  type RealtimeWireEvent,
} from './realtimeApi';

export type ConnectionStatus =
  | 'disabled'
  | 'connecting'
  | 'live'
  | 'reconnecting'
  | 'paused'
  | 'offline';

export interface EventSourceLike {
  readyState: number;
  onopen: ((ev: Event) => unknown) | null;
  onerror: ((ev: Event) => unknown) | null;
  addEventListener: (type: string, listener: EventListener) => void;
  close: () => void;
}

export type EventSourceFactory = (url: string) => EventSourceLike;

export interface StreamSubscriptionSpec {
  module: RealtimeModuleKey;
  topics: string[];
  prefixTopics?: string[];
  onInvalidate: (event: RealtimeWireEvent) => void;
  onResync?: (event: RealtimeResyncEvent) => void;
}

interface InternalSubscriber extends StreamSubscriptionSpec {
  id: number;
}

export interface EventStreamSnapshot {
  status: ConnectionStatus;
  config: PublicRealtimeConfigView;
}

const STREAM_ENDPOINT = '/api/v1/events/stream';
const CONFIG_BROADCAST_CHANNEL = 'eventhub-realtime-config';
const DISCONNECT_GRACE_MS = 150;
const VISIBILITY_PAUSE_MS = 5_000;
const RECONNECT_BACKOFF_MS = [1_000, 2_000, 4_000, 8_000, 15_000, 30_000] as const;

function defaultEventSourceFactory(url: string): EventSourceLike {
  return new EventSource(url, { withCredentials: true });
}

/**
 * The stream URL for the tab's current identity. `EventSource` cannot send headers, so the
 * identity travels as `account_context` (ADR-multi-account 3.6); it is rebuilt on every
 * (re)connect.
 */
export function buildEventStreamUrl(): string {
  const context = getCurrentAccountContext();
  if (!isValidAccountContextValue(context)) return STREAM_ENDPOINT;
  return `${STREAM_ENDPOINT}?account_context=${encodeURIComponent(context)}`;
}

function isModuleEffective(
  config: PublicRealtimeConfigView,
  module: RealtimeModuleKey,
): boolean {
  return Boolean(config.enabled && config.modules[module]);
}

function matchesTopic(spec: StreamSubscriptionSpec, topic: string): boolean {
  if (spec.topics.includes(topic)) return true;
  if (spec.prefixTopics && spec.prefixTopics.some((prefix) => topic.startsWith(prefix))) {
    return true;
  }
  return false;
}

export class EventStreamManager {
  private source: EventSourceLike | null = null;
  private status: ConnectionStatus = 'disabled';
  private config: PublicRealtimeConfigView = { ...DISABLED_REALTIME_CONFIG };
  private authKey = 'init';
  private subscribers = new Map<number, InternalSubscriber>();
  private stateListeners = new Set<(snapshot: EventStreamSnapshot) => void>();
  private nextSubscriberId = 1;
  private reconnectAttempt = 0;
  private hasOpenedOnce = false;
  private needsResyncOnOpen = false;
  private disconnectGraceTimer: number | null = null;
  private reconnectTimer: number | null = null;
  private visibilityPauseTimer: number | null = null;
  private hiddenPaused = false;
  private suspended = false;
  private envListenersAttached = false;
  private broadcastChannel: BroadcastChannel | null = null;
  private sourceFactory: EventSourceFactory;
  private configFetcher: () => Promise<PublicRealtimeConfigView>;

  constructor(options?: {
    sourceFactory?: EventSourceFactory;
    configFetcher?: () => Promise<PublicRealtimeConfigView>;
  }) {
    this.sourceFactory = options?.sourceFactory ?? defaultEventSourceFactory;
    this.configFetcher = options?.configFetcher ?? (() => getPublicRealtimeConfig());
  }

  getSnapshot(): EventStreamSnapshot {
    return {
      status: this.status,
      config: this.config,
    };
  }

  subscribeState(listener: (snapshot: EventStreamSnapshot) => void): () => void {
    this.stateListeners.add(listener);
    listener(this.getSnapshot());
    return () => {
      this.stateListeners.delete(listener);
    };
  }

  subscribe(spec: StreamSubscriptionSpec): () => void {
    const id = this.nextSubscriberId++;
    this.subscribers.set(id, { ...spec, id });
    this.attachEnvListeners();
    this.clearDisconnectGraceTimer();
    this.reconcileConnection();

    return () => {
      this.subscribers.delete(id);
      if (this.subscribers.size === 0) {
        this.scheduleDisconnectGrace();
      }
    };
  }

  setAuthKey(nextAuthKey: string): void {
    if (this.authKey === nextAuthKey) return;
    const prevKey = this.authKey;
    this.authKey = nextAuthKey;
    // Wait until initial auth check completes before opening an authenticated stream.
    if (nextAuthKey === 'loading') {
      this.closeSource();
      this.clearReconnectTimer();
      if (this.config.enabled) {
        this.setStatus('disabled');
      }
      return;
    }
    if (prevKey !== 'init' && prevKey !== 'loading' && this.source) {
      // Session or kiosk lock transitioned; tear down old SSE stream and rebind cleanly.
      this.closeSource();
      this.clearReconnectTimer();
      this.reconnectAttempt = 0;
      this.needsResyncOnOpen = true;
    }
    this.reconcileConnection();
  }

  /**
   * Closes the stream and keeps it closed while the tab is blocked by an account transition;
   * nothing reconnects until `resume()`.
   */
  suspend(): void {
    this.suspended = true;
    this.closeSource();
    this.clearReconnectTimer();
    if (this.config.enabled) {
      this.needsResyncOnOpen = true;
      this.setStatus('paused');
    }
  }

  resume(): void {
    if (!this.suspended) return;
    this.suspended = false;
    this.reconnectAttempt = 0;
    this.reconcileConnection();
  }

  isSuspended(): boolean {
    return this.suspended;
  }

  applyConfig(nextConfig: PublicRealtimeConfigView, broadcast = false): void {
    const prevConfig = this.config;
    // Ignore obviously stale lower versions when global/modules haven't flipped from disabled->enabled.
    if (
      nextConfig.version > 0 &&
      prevConfig.version > 0 &&
      nextConfig.version < prevConfig.version &&
      nextConfig.enabled === prevConfig.enabled
    ) {
      return;
    }

    const becameEnabled = !prevConfig.enabled && nextConfig.enabled;
    const becameDisabled = prevConfig.enabled && !nextConfig.enabled;

    const reenabledModules = new Set<string>();
    if (nextConfig.enabled) {
      for (const [key, enabledNow] of Object.entries(nextConfig.modules)) {
        const wasEffective = Boolean(prevConfig.enabled && prevConfig.modules[key]);
        if (enabledNow && !wasEffective) {
          reenabledModules.add(key);
        }
      }
    }

    this.config = {
      enabled: Boolean(nextConfig.enabled),
      modules: { ...nextConfig.modules },
      version: nextConfig.version,
    };

    if (broadcast && this.broadcastChannel) {
      try {
        this.broadcastChannel.postMessage(this.config);
      } catch {
        // Ignore BroadcastChannel serialization/closure errors.
      }
    }

    if (becameDisabled || !this.config.enabled) {
      this.closeSource();
      this.clearReconnectTimer();
      this.clearDisconnectGraceTimer();
      this.reconnectAttempt = 0;
      this.needsResyncOnOpen = false;
      this.setStatus('disabled');
      this.emitState();
      return;
    }

    this.emitState();

    if (becameEnabled) {
      this.needsResyncOnOpen = this.hasOpenedOnce;
      this.reconcileConnection();
    } else if (reenabledModules.size > 0) {
      this.triggerModuleResync(reenabledModules);
    }
  }

  private emitState(): void {
    const snap = this.getSnapshot();
    for (const listener of this.stateListeners) {
      listener(snap);
    }
  }

  private setStatus(next: ConnectionStatus): void {
    if (this.status === next) return;
    this.status = next;
    this.emitState();
  }

  private isBrowserOffline(): boolean {
    return typeof navigator !== 'undefined' && navigator.onLine === false;
  }

  private isDocumentHidden(): boolean {
    return typeof document !== 'undefined' && document.visibilityState === 'hidden';
  }

  private reconcileConnection(): void {
    if (!this.config.enabled || this.authKey === 'loading') {
      this.closeSource();
      this.clearReconnectTimer();
      this.setStatus('disabled');
      return;
    }

    if (this.suspended) {
      this.closeSource();
      this.clearReconnectTimer();
      this.setStatus('paused');
      return;
    }

    if (this.isBrowserOffline()) {
      this.closeSource();
      this.clearReconnectTimer();
      this.setStatus('offline');
      return;
    }

    if (this.hiddenPaused) {
      this.closeSource();
      this.clearReconnectTimer();
      this.setStatus('paused');
      return;
    }

    if (this.subscribers.size === 0) {
      if (!this.source && this.reconnectTimer === null) {
        this.setStatus('disabled');
      }
      return;
    }

    if (this.source || this.reconnectTimer !== null) {
      return;
    }

    this.openSource();
  }

  private openSource(): void {
    if (this.source || !this.config.enabled || this.suspended) return;
    this.setStatus(this.hasOpenedOnce ? 'reconnecting' : 'connecting');

    let src: EventSourceLike;
    try {
      src = this.sourceFactory(buildEventStreamUrl());
    } catch {
      this.scheduleReconnect();
      return;
    }
    this.source = src;

    src.onopen = () => {
      if (this.source !== src) return;
      const wasReconnect = this.hasOpenedOnce || this.needsResyncOnOpen;
      this.hasOpenedOnce = true;
      this.needsResyncOnOpen = false;
      this.reconnectAttempt = 0;
      this.clearReconnectTimer();
      this.setStatus('live');
      if (wasReconnect) {
        this.dispatchResync({ reason: 'reconnected' });
      }
    };

    src.addEventListener('invalidate', (rawEvent: Event) => {
      if (this.source !== src) return;
      const message = rawEvent as MessageEvent<string>;
      if (typeof message.data !== 'string') return;
      try {
        const parsed = JSON.parse(message.data) as RealtimeWireEvent;
        this.dispatchInvalidate(parsed);
      } catch {
        // Ignore malformed frame safely.
      }
    });

    src.addEventListener('config_changed', (rawEvent: Event) => {
      if (this.source !== src) return;
      const message = rawEvent as MessageEvent<string>;
      if (typeof message.data !== 'string') return;
      try {
        const parsed = JSON.parse(message.data) as PublicRealtimeConfigView;
        this.applyConfig(parsed, true);
      } catch {
        // Ignore malformed frame safely.
      }
    });

    src.addEventListener('resync', (rawEvent: Event) => {
      if (this.source !== src) return;
      const message = rawEvent as MessageEvent<string>;
      let parsed: RealtimeResyncEvent = { reason: 'lagged' };
      if (typeof message.data === 'string' && message.data.trim().length > 0) {
        try {
          parsed = JSON.parse(message.data) as RealtimeResyncEvent;
        } catch {
          // Keep default resync payload.
        }
      }
      this.dispatchResync(parsed);
    });

    src.onerror = () => {
      if (this.source !== src) return;
      this.closeSource();
      this.needsResyncOnOpen = true;

      if (!this.config.enabled) {
        this.setStatus('disabled');
        return;
      }
      if (this.isBrowserOffline()) {
        this.setStatus('offline');
        return;
      }
      if (this.hiddenPaused) {
        this.setStatus('paused');
        return;
      }

      // Check centralized config before scheduling reconnect so 503 realtime_disabled halts cleanly.
      void this.configFetcher()
        .then((latest) => {
          this.applyConfig(latest, false);
          if (latest.enabled && this.subscribers.size > 0 && !this.hiddenPaused && !this.isBrowserOffline()) {
            this.scheduleReconnect();
          }
        })
        .catch(() => {
          if (this.config.enabled && this.subscribers.size > 0 && !this.hiddenPaused && !this.isBrowserOffline()) {
            this.scheduleReconnect();
          }
        });
    };
  }

  private dispatchInvalidate(wire: RealtimeWireEvent): void {
    if (!this.config.enabled) return;
    for (const sub of this.subscribers.values()) {
      if (!isModuleEffective(this.config, sub.module)) continue;
      if (wire.module && wire.module !== sub.module) continue;
      if (matchesTopic(sub, wire.topic)) {
        sub.onInvalidate(wire);
      }
    }
  }

  private dispatchResync(event: RealtimeResyncEvent): void {
    if (!this.config.enabled) return;
    for (const sub of this.subscribers.values()) {
      if (!isModuleEffective(this.config, sub.module)) continue;
      sub.onResync?.(event);
    }
  }

  private triggerModuleResync(modules: Set<string>): void {
    if (!this.config.enabled) return;
    for (const sub of this.subscribers.values()) {
      if (modules.has(sub.module) && isModuleEffective(this.config, sub.module)) {
        sub.onResync?.({ reason: 'module_enabled' });
      }
    }
  }

  private scheduleReconnect(): void {
    if (this.reconnectTimer !== null || !this.config.enabled || this.subscribers.size === 0) {
      return;
    }
    this.setStatus('reconnecting');
    const idx = Math.min(this.reconnectAttempt, RECONNECT_BACKOFF_MS.length - 1);
    const baseDelay = RECONNECT_BACKOFF_MS[idx];
    const jitter = Math.floor(Math.random() * 500);
    this.reconnectAttempt += 1;
    this.reconnectTimer = window.setTimeout(() => {
      this.reconnectTimer = null;
      this.reconcileConnection();
    }, baseDelay + jitter);
  }

  private scheduleDisconnectGrace(): void {
    this.clearDisconnectGraceTimer();
    this.disconnectGraceTimer = window.setTimeout(() => {
      this.disconnectGraceTimer = null;
      if (this.subscribers.size === 0) {
        this.closeSource();
        this.clearReconnectTimer();
        if (this.config.enabled) {
          this.setStatus('disabled');
        }
      }
    }, DISCONNECT_GRACE_MS);
  }

  private closeSource(): void {
    if (!this.source) return;
    const old = this.source;
    this.source = null;
    old.onopen = null;
    old.onerror = null;
    try {
      old.close();
    } catch {
      // Ignore close errors.
    }
  }

  private clearDisconnectGraceTimer(): void {
    if (this.disconnectGraceTimer !== null) {
      window.clearTimeout(this.disconnectGraceTimer);
      this.disconnectGraceTimer = null;
    }
  }

  private clearReconnectTimer(): void {
    if (this.reconnectTimer !== null) {
      window.clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
  }

  private clearVisibilityPauseTimer(): void {
    if (this.visibilityPauseTimer !== null) {
      window.clearTimeout(this.visibilityPauseTimer);
      this.visibilityPauseTimer = null;
    }
  }

  private handleVisibilityChange = (): void => {
    if (this.isDocumentHidden()) {
      this.clearVisibilityPauseTimer();
      this.visibilityPauseTimer = window.setTimeout(() => {
        this.visibilityPauseTimer = null;
        if (this.isDocumentHidden()) {
          this.hiddenPaused = true;
          this.needsResyncOnOpen = true;
          this.closeSource();
          this.clearReconnectTimer();
          if (this.config.enabled) {
            this.setStatus('paused');
          }
        }
      }, VISIBILITY_PAUSE_MS);
      return;
    }

    this.clearVisibilityPauseTimer();
    const wasPaused = this.hiddenPaused;
    this.hiddenPaused = false;
    if (wasPaused && this.config.enabled) {
      this.needsResyncOnOpen = true;
      this.reconnectAttempt = 0;
      this.reconcileConnection();
    }
  };

  private handleOnline = (): void => {
    if (this.config.enabled) {
      this.needsResyncOnOpen = true;
      this.reconnectAttempt = 0;
      this.reconcileConnection();
    }
  };

  private handleOffline = (): void => {
    this.closeSource();
    this.clearReconnectTimer();
    if (this.config.enabled) {
      this.needsResyncOnOpen = true;
      this.setStatus('offline');
    }
  };

  private attachEnvListeners(): void {
    if (this.envListenersAttached || typeof window === 'undefined') return;
    this.envListenersAttached = true;

    if (typeof document !== 'undefined') {
      document.addEventListener('visibilitychange', this.handleVisibilityChange);
    }
    window.addEventListener('online', this.handleOnline);
    window.addEventListener('offline', this.handleOffline);

    if (typeof BroadcastChannel !== 'undefined' && !this.broadcastChannel) {
      try {
        const ch = new BroadcastChannel(CONFIG_BROADCAST_CHANNEL);
        ch.onmessage = (event: MessageEvent<PublicRealtimeConfigView>) => {
          if (event.data && typeof event.data.enabled === 'boolean') {
            this.applyConfig(event.data, false);
          }
        };
        this.broadcastChannel = ch;
      } catch {
        this.broadcastChannel = null;
      }
    }
  }

  reset(): void {
    this.closeSource();
    this.clearDisconnectGraceTimer();
    this.clearReconnectTimer();
    this.clearVisibilityPauseTimer();
    this.subscribers.clear();
    this.stateListeners.clear();
    this.hiddenPaused = false;
    this.suspended = false;
    this.hasOpenedOnce = false;
    this.needsResyncOnOpen = false;
    this.reconnectAttempt = 0;
    this.authKey = 'init';
    this.config = { ...DISABLED_REALTIME_CONFIG };
    this.status = 'disabled';

    if (this.envListenersAttached && typeof window !== 'undefined') {
      if (typeof document !== 'undefined') {
        document.removeEventListener('visibilitychange', this.handleVisibilityChange);
      }
      window.removeEventListener('online', this.handleOnline);
      window.removeEventListener('offline', this.handleOffline);
      this.envListenersAttached = false;
    }
    if (this.broadcastChannel) {
      try {
        this.broadcastChannel.close();
      } catch {
        // Ignore close errors.
      }
      this.broadcastChannel = null;
    }
  }
}

export const eventStreamManager = new EventStreamManager();
