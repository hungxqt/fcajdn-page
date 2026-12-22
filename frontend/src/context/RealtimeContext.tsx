import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from 'react';
import { useOptionalAuth } from './AuthContext';
import { getAccountContextSnapshot, subscribeAccountContext } from '../lib/accountContext';
import {
  eventStreamManager,
  type ConnectionStatus,
  type StreamSubscriptionSpec,
} from '../lib/eventStream';
import {
  DISABLED_REALTIME_CONFIG,
  getPublicRealtimeConfig,
  type PublicRealtimeConfigView,
  type RealtimeModuleKey,
} from '../lib/realtimeApi';

export interface RealtimeContextValue {
  config: PublicRealtimeConfigView;
  status: ConnectionStatus;
  configLoaded: boolean;
  isModuleEnabled: (module: RealtimeModuleKey) => boolean;
  subscribe: (spec: StreamSubscriptionSpec) => () => void;
  applyServerConfig: (next: PublicRealtimeConfigView) => void;
  refreshConfig: () => Promise<PublicRealtimeConfigView>;
}

const FALLBACK_REALTIME_CONTEXT: RealtimeContextValue = {
  config: DISABLED_REALTIME_CONFIG,
  status: 'disabled',
  configLoaded: false,
  isModuleEnabled: () => false,
  subscribe: () => () => {},
  applyServerConfig: () => {},
  refreshConfig: async () => DISABLED_REALTIME_CONFIG,
};

const RealtimeContext = createContext<RealtimeContextValue | null>(null);

export function RealtimeProvider({ children }: { children: ReactNode }) {
  const auth = useOptionalAuth();
  const accountContext = useSyncExternalStore(subscribeAccountContext, getAccountContextSnapshot);
  const [snapshot, setSnapshot] = useState(() => eventStreamManager.getSnapshot());
  const [configLoaded, setConfigLoaded] = useState(false);

  // The stream URL carries the tab's identity, so a new identity reconnects; while the tab is
  // blocked by an account transition the stream stays suspended (ADR-multi-account 3.9.3).
  const authKey = auth
    ? auth.status === 'loading'
      ? 'loading'
      : `${auth.status}:${auth.user?.id ?? 'guest'}:${auth.kioskLockedEventId ?? 'unlocked'}:${
          accountContext.mode === 'blocked' ? 'blocked' : (accountContext.current ?? 'unknown')
        }`
    : 'guest';

  useEffect(() => {
    const unsubscribe = eventStreamManager.subscribeState((next) => {
      setSnapshot(next);
    });
    return unsubscribe;
  }, []);

  useEffect(() => {
    eventStreamManager.setAuthKey(authKey);
  }, [authKey]);

  const refreshConfig = useCallback(async () => {
    try {
      const next = await getPublicRealtimeConfig();
      eventStreamManager.applyConfig(next, false);
      setConfigLoaded(true);
      return next;
    } catch {
      eventStreamManager.applyConfig(DISABLED_REALTIME_CONFIG, false);
      setConfigLoaded(true);
      return DISABLED_REALTIME_CONFIG;
    }
  }, []);

  useEffect(() => {
    const controller = new AbortController();
    void getPublicRealtimeConfig(controller.signal)
      .then((next) => {
        if (!controller.signal.aborted) {
          eventStreamManager.applyConfig(next, false);
          setConfigLoaded(true);
        }
      })
      .catch(() => {
        if (!controller.signal.aborted) {
          eventStreamManager.applyConfig(DISABLED_REALTIME_CONFIG, false);
          setConfigLoaded(true);
        }
      });

    return () => {
      controller.abort();
    };
  }, [authKey]);

  const applyServerConfig = useCallback((next: PublicRealtimeConfigView) => {
    eventStreamManager.applyConfig(next, true);
    setConfigLoaded(true);
  }, []);

  const isModuleEnabled = useCallback(
    (module: RealtimeModuleKey) =>
      Boolean(snapshot.config.enabled && snapshot.config.modules[module]),
    [snapshot.config],
  );

  const subscribe = useCallback(
    (spec: StreamSubscriptionSpec) => eventStreamManager.subscribe(spec),
    [],
  );

  const value = useMemo<RealtimeContextValue>(
    () => ({
      config: snapshot.config,
      status: snapshot.status,
      configLoaded,
      isModuleEnabled,
      subscribe,
      applyServerConfig,
      refreshConfig,
    }),
    [
      snapshot.config,
      snapshot.status,
      configLoaded,
      isModuleEnabled,
      subscribe,
      applyServerConfig,
      refreshConfig,
    ],
  );

  return <RealtimeContext.Provider value={value}>{children}</RealtimeContext.Provider>;
}

// eslint-disable-next-line react-refresh/only-export-components
export function useRealtime(): RealtimeContextValue {
  return useContext(RealtimeContext) ?? FALLBACK_REALTIME_CONTEXT;
}
