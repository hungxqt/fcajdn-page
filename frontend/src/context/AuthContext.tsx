import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from 'react';
import {
  apiFetch,
  ApiError,
  setAdminMfaRequiredHandler,
  setUnauthorizedHandler,
  triggerOfflineCheckInClear,
} from '../lib/api';
import {
  clearAvatarCache,
  clearPendingAvatarAttempt,
  revokeUserPreviousAvatar,
  setAvatarAuthUser,
  setAvatarUnauthorizedHandler,
} from '../lib/avatarCache';
import { clearCsrfToken, setCsrfToken } from '../lib/csrf';
import { purgeLegacyAuthStorage } from '../lib/storage';
import type {
  LoginFlowOutcome,
  LoginOutcomeResponse,
  LoginResponse,
  MessageResponse,
  UserView,
} from '../types/api';

export type AuthStatus = 'loading' | 'authenticated' | 'unauthenticated';

const AUTH_CHANNEL_NAME = 'eventhub-auth';

type AuthBroadcastMessage =
  | { type: 'login'; userId: string }
  | { type: 'logout' };

interface AuthContextValue {
  user: UserView | null;
  status: AuthStatus;
  loading: boolean;
  sessionError: string | null;
  suspendedReason: string | null;
  deactivatedReason?: string | null;
  adminMfaEnrollmentRequired?: boolean;
  isAdmin: boolean;
  login: (email: string, password: string) => Promise<LoginFlowOutcome>;
  completeMfaLogin: (params: {
    mfaChallengeToken: string;
    code?: string;
    recoveryCode?: string;
  }) => Promise<UserView>;
  completePasskeyLogin: (response: LoginResponse) => UserView;
  register: (params: {
    email: string;
    password: string;
    name: string;
    subscribe_event_announcements: boolean;
  }) => Promise<MessageResponse>;
  logout: (options?: unknown) => Promise<void>;
  logoutAll: () => Promise<void>;
  refreshUser: () => Promise<UserView | null>;
  setUserDirectly: (user: UserView | null) => void;
  clearSuspendedFlag: () => void;
  clearDeactivatedFlag?: () => void;
}

const AuthContext = createContext<AuthContextValue | null>(null);

export function AuthProvider({ children }: { children: ReactNode }) {
  const [user, setUser] = useState<UserView | null>(null);
  const [status, setStatus] = useState<AuthStatus>('loading');
  const [sessionError, setSessionError] = useState<string | null>(null);
  const [suspendedReason, setSuspendedReason] = useState<string | null>(null);
  const [deactivatedReason, setDeactivatedReason] = useState<string | null>(null);
  const [adminMfaEnrollmentRequired, setAdminMfaEnrollmentRequired] = useState(false);

  const userRef = useRef<UserView | null>(null);
  const sessionErrorRef = useRef<string | null>(null);
  const stateEpochRef = useRef(0);
  const activeMeAbortRef = useRef<AbortController | null>(null);
  const authChannelRef = useRef<BroadcastChannel | null>(null);

  const postAuthBroadcast = useCallback((msg: AuthBroadcastMessage) => {
    const existing = authChannelRef.current;
    if (existing) {
      try {
        existing.postMessage(msg);
      } catch {
        // BroadcastChannel may be closed or blocked in restricted browsing modes.
      }
      return;
    }
    if (typeof BroadcastChannel === 'undefined') return;
    try {
      const ch = new BroadcastChannel(AUTH_CHANNEL_NAME);
      ch.postMessage(msg);
      ch.close();
    } catch {
      // BroadcastChannel may be blocked in restricted browsing modes.
    }
  }, []);

  const applyUserState = useCallback((nextUser: UserView | null) => {
    const prevAvatarId = userRef.current?.avatar?.id;
    const nextAvatarId = nextUser?.avatar?.id;
    if (prevAvatarId && prevAvatarId !== nextAvatarId) {
      revokeUserPreviousAvatar(prevAvatarId, nextAvatarId);
    }
    setAvatarAuthUser(nextUser?.id ?? null);
    userRef.current = nextUser;
    setUser(nextUser);
    if (!nextUser || nextUser.role !== 'admin' || nextUser.mfa_enabled) {
      setAdminMfaEnrollmentRequired(false);
    }
    setStatus(nextUser ? 'authenticated' : 'unauthenticated');
  }, []);

  const updateSessionError = useCallback((msg: string | null) => {
    sessionErrorRef.current = msg;
    setSessionError(msg);
  }, []);

  const cancelPendingMeFetch = useCallback(() => {
    stateEpochRef.current += 1;
    activeMeAbortRef.current?.abort();
    activeMeAbortRef.current = null;
  }, []);

  const setUserDirectly = useCallback(
    (nextUser: UserView | null) => {
      cancelPendingMeFetch();
      updateSessionError(null);
      if (!nextUser) {
        clearAvatarCache();
      }
      applyUserState(nextUser);
    },
    [applyUserState, cancelPendingMeFetch, updateSessionError],
  );

  const clearLocalAuthState = useCallback(() => {
    cancelPendingMeFetch();
    clearCsrfToken();
    purgeLegacyAuthStorage();
    clearAvatarCache();
    clearPendingAvatarAttempt();
    triggerOfflineCheckInClear();
    updateSessionError(null);
    applyUserState(null);
  }, [applyUserState, cancelPendingMeFetch, updateSessionError]);

  const logout = useCallback(
    async (options?: unknown) => {
      const localOnly =
        typeof options === 'object' &&
        options !== null &&
        'localOnly' in options &&
        (options as { localOnly?: unknown }).localOnly === true;
      if (!localOnly) {
        try {
          await apiFetch<void>('/api/v1/auth/logout', {
            method: 'POST',
            skipAuthRedirect: true,
          });
        } catch {
          // Best-effort revocation; local auth state and channel broadcast still clear cleanly.
        }
      }
      clearLocalAuthState();
      postAuthBroadcast({ type: 'logout' });
    },
    [clearLocalAuthState, postAuthBroadcast],
  );

  const refreshUser = useCallback(async (): Promise<UserView | null> => {
    activeMeAbortRef.current?.abort();
    const controller = new AbortController();
    activeMeAbortRef.current = controller;
    const requestEpoch = ++stateEpochRef.current;

    try {
      const me = await apiFetch<UserView>('/api/v1/me', {
        skipAuthRedirect: true,
        retryOnTransient: false,
        signal: controller.signal,
      });
      if (controller.signal.aborted || stateEpochRef.current !== requestEpoch) {
        return null;
      }
      if (me.status === 'suspended') {
        clearCsrfToken();
        purgeLegacyAuthStorage();
        clearAvatarCache();
        clearPendingAvatarAttempt();
        triggerOfflineCheckInClear();
        updateSessionError(null);
        applyUserState(null);
        setDeactivatedReason(null);
        setSuspendedReason('Your account is suspended.');
        return null;
      }
      if (me.status === 'deactivated') {
        clearCsrfToken();
        purgeLegacyAuthStorage();
        clearAvatarCache();
        clearPendingAvatarAttempt();
        triggerOfflineCheckInClear();
        updateSessionError(null);
        applyUserState(null);
        setSuspendedReason(null);
        setDeactivatedReason('This account is deactivated.');
        return null;
      }
      updateSessionError(null);
      applyUserState(me);
      setSuspendedReason(null);
      setDeactivatedReason(null);
      return me;
    } catch (err) {
      if (
        (err instanceof DOMException && err.name === 'AbortError') ||
        controller.signal.aborted ||
        stateEpochRef.current !== requestEpoch
      ) {
        return null;
      }
      if (err instanceof ApiError && err.code === 'account_suspended') {
        clearCsrfToken();
        purgeLegacyAuthStorage();
        clearAvatarCache();
        clearPendingAvatarAttempt();
        triggerOfflineCheckInClear();
        updateSessionError(null);
        applyUserState(null);
        setDeactivatedReason(null);
        setSuspendedReason('Your account is suspended.');
        return null;
      }
      if (err instanceof ApiError && err.code === 'account_deactivated') {
        clearCsrfToken();
        purgeLegacyAuthStorage();
        clearAvatarCache();
        clearPendingAvatarAttempt();
        triggerOfflineCheckInClear();
        updateSessionError(null);
        applyUserState(null);
        setSuspendedReason(null);
        setDeactivatedReason('This account is deactivated.');
        return null;
      }
      if (err instanceof ApiError && (err.status === 401 || err.status === 403)) {
        clearCsrfToken();
        purgeLegacyAuthStorage();
        clearAvatarCache();
        triggerOfflineCheckInClear();
        updateSessionError(null);
        applyUserState(null);
        return null;
      }

      // Transient network or 5xx error: preserve any existing authenticated user and avoid
      // concluding the session expired on a temporary outage.
      if (userRef.current) {
        setStatus('authenticated');
        return userRef.current;
      }
      const message =
        err instanceof ApiError
          ? err.description
          : 'Could not reach the server to check your session.';
      updateSessionError(message);
      setStatus('unauthenticated');
      return null;
    } finally {
      if (activeMeAbortRef.current === controller) {
        activeMeAbortRef.current = null;
      }
    }
  }, [applyUserState, updateSessionError]);

  useEffect(() => {
    const handleUnauthorized = () => {
      cancelPendingMeFetch();
      clearCsrfToken();
      purgeLegacyAuthStorage();
      clearAvatarCache();
      triggerOfflineCheckInClear();
      updateSessionError(null);
      applyUserState(null);
      postAuthBroadcast({ type: 'logout' });
    };
    setUnauthorizedHandler(handleUnauthorized);
    setAvatarUnauthorizedHandler(handleUnauthorized);
    setAdminMfaRequiredHandler(() => {
      setAdminMfaEnrollmentRequired(true);
    });
    return () => {
      setUnauthorizedHandler(null);
      setAvatarUnauthorizedHandler(null);
      setAdminMfaRequiredHandler(null);
    };
  }, [applyUserState, cancelPendingMeFetch, postAuthBroadcast, updateSessionError]);

  useEffect(() => {
    purgeLegacyAuthStorage();
    let active = true;
    Promise.resolve().then(() => {
      if (active) {
        void refreshUser();
      }
    });
    return () => {
      active = false;
      activeMeAbortRef.current?.abort();
      activeMeAbortRef.current = null;
      clearAvatarCache();
    };
  }, [refreshUser]);

  useEffect(() => {
    const handleFocusOrOnline = () => {
      if (userRef.current || sessionErrorRef.current) {
        void refreshUser();
      }
    };
    const handleVisibility = () => {
      if (document.visibilityState === 'visible' && (userRef.current || sessionErrorRef.current)) {
        void refreshUser();
      }
    };
    window.addEventListener('focus', handleFocusOrOnline);
    window.addEventListener('online', handleFocusOrOnline);
    document.addEventListener('visibilitychange', handleVisibility);
    return () => {
      window.removeEventListener('focus', handleFocusOrOnline);
      window.removeEventListener('online', handleFocusOrOnline);
      document.removeEventListener('visibilitychange', handleVisibility);
    };
  }, [refreshUser]);

  useEffect(() => {
    if (typeof BroadcastChannel === 'undefined') return;
    const channel = new BroadcastChannel(AUTH_CHANNEL_NAME);
    authChannelRef.current = channel;
    const onMessage = (event: MessageEvent<AuthBroadcastMessage>) => {
      const msg = event.data;
      if (!msg || typeof msg !== 'object') return;
      if (msg.type === 'logout') {
        clearLocalAuthState();
      } else if (msg.type === 'login') {
        clearCsrfToken();
        clearAvatarCache();
        void refreshUser();
      }
    };
    channel.addEventListener('message', onMessage);
    return () => {
      if (authChannelRef.current === channel) {
        authChannelRef.current = null;
      }
      channel.removeEventListener('message', onMessage);
      channel.close();
    };
  }, [clearLocalAuthState, refreshUser]);

  const login = useCallback(
    async (email: string, password: string): Promise<LoginFlowOutcome> => {
      setSuspendedReason(null);
      setDeactivatedReason(null);
      updateSessionError(null);
      const data = await apiFetch<LoginOutcomeResponse>('/api/v1/auth/login', {
        method: 'POST',
        body: { email: email.trim(), password },
        skipAuthRedirect: true,
      });
      if ('status' in data && data.status === 'mfa_required') {
        return {
          status: 'mfa_required',
          mfaChallengeToken: data.mfa_challenge_token,
          expiresIn: data.expires_in,
        };
      }
      cancelPendingMeFetch();
      clearAvatarCache();
      if (data.csrf_token) {
        setCsrfToken(data.csrf_token);
      }
      applyUserState(data.user);
      postAuthBroadcast({ type: 'login', userId: data.user.id });
      return { status: 'authenticated', user: data.user };
    },
    [applyUserState, cancelPendingMeFetch, postAuthBroadcast, updateSessionError],
  );

  const completeMfaLogin = useCallback(
    async (params: {
      mfaChallengeToken: string;
      code?: string;
      recoveryCode?: string;
    }): Promise<UserView> => {
      setSuspendedReason(null);
      setDeactivatedReason(null);
      const data = await apiFetch<LoginResponse>('/api/v1/auth/login/mfa', {
        method: 'POST',
        body: {
          mfa_challenge_token: params.mfaChallengeToken,
          code: params.code ?? null,
          recovery_code: params.recoveryCode ?? null,
        },
        skipAuthRedirect: true,
      });
      cancelPendingMeFetch();
      clearAvatarCache();
      if (data.csrf_token) {
        setCsrfToken(data.csrf_token);
      }
      applyUserState(data.user);
      postAuthBroadcast({ type: 'login', userId: data.user.id });
      return data.user;
    },
    [applyUserState, cancelPendingMeFetch, postAuthBroadcast],
  );

  const completePasskeyLogin = useCallback(
    (data: LoginResponse): UserView => {
      setSuspendedReason(null);
      setDeactivatedReason(null);
      updateSessionError(null);
      cancelPendingMeFetch();
      clearAvatarCache();
      if (data.csrf_token) {
        setCsrfToken(data.csrf_token);
      }
      applyUserState(data.user);
      postAuthBroadcast({ type: 'login', userId: data.user.id });
      return data.user;
    },
    [applyUserState, cancelPendingMeFetch, postAuthBroadcast, updateSessionError],
  );

  const register = useCallback(
    async (params: {
      email: string;
      password: string;
      name: string;
      subscribe_event_announcements: boolean;
    }): Promise<MessageResponse> => {
      return apiFetch<MessageResponse>('/api/v1/auth/register', {
        method: 'POST',
        body: {
          email: params.email.trim(),
          password: params.password,
          name: params.name.trim(),
          subscribe_event_announcements: params.subscribe_event_announcements,
        },
        skipAuthRedirect: true,
      });
    },
    [],
  );

  const logoutAll = useCallback(async () => {
    try {
      await apiFetch<void>('/api/v1/auth/logout-all', { method: 'POST', skipAuthRedirect: true });
    } finally {
      clearLocalAuthState();
      postAuthBroadcast({ type: 'logout' });
    }
  }, [clearLocalAuthState, postAuthBroadcast]);

  const clearSuspendedFlag = useCallback(() => {
    setSuspendedReason(null);
  }, []);

  const clearDeactivatedFlag = useCallback(() => {
    setDeactivatedReason(null);
  }, []);

  const value = useMemo<AuthContextValue>(
    () => ({
      user,
      status,
      loading: status === 'loading',
      sessionError,
      suspendedReason,
      deactivatedReason,
      adminMfaEnrollmentRequired,
      isAdmin: user?.role === 'admin',
      login,
      completeMfaLogin,
      completePasskeyLogin,
      register,
      logout,
      logoutAll,
      refreshUser,
      setUserDirectly,
      clearSuspendedFlag,
      clearDeactivatedFlag,
    }),
    [
      user,
      status,
      sessionError,
      suspendedReason,
      deactivatedReason,
      adminMfaEnrollmentRequired,
      login,
      completeMfaLogin,
      completePasskeyLogin,
      register,
      logout,
      logoutAll,
      refreshUser,
      setUserDirectly,
      clearSuspendedFlag,
      clearDeactivatedFlag,
    ],
  );

  return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>;
}

// eslint-disable-next-line react-refresh/only-export-components
export function useOptionalAuth(): AuthContextValue | null {
  return useContext(AuthContext);
}

// eslint-disable-next-line react-refresh/only-export-components
export function useAuth(): AuthContextValue {
  const ctx = useContext(AuthContext);
  if (!ctx) {
    throw new Error('useAuth must be used inside AuthProvider');
  }
  return ctx;
}
