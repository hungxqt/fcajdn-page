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
import {
  advanceSessionCsrfEpoch,
  bootstrapAuth,
  clearCsrfToken,
  invalidateCsrfEpoch,
} from '../lib/csrf';
import { getFriendlyErrorMessage } from '../lib/errors';
import { isAbortError } from '../lib/httpRetry';
import { purgeLegacyAuthStorage } from '../lib/storage';
import { clearAllRegistrationDrafts } from '../lib/registrationDraft';
import type {
  LoginFlowOutcome,
  LoginOutcomeResponse,
  LoginResponse,
  MessageResponse,
  UserView,
} from '../types/api';

export type AuthStatus = 'loading' | 'authenticated' | 'unauthenticated';

export type AuthPhase =
  | 'initializing'
  | 'guest'
  | 'authenticating'
  | 'verifying_mfa'
  | 'recovering_session'
  | 'authenticated'
  | 'error';

const AUTH_CHANNEL_NAME = 'eventhub-auth';
const LOGIN_OPERATION_TIMEOUT_MS = 30_000;

type AuthBroadcastMessage =
  | { type: 'login'; userId: string }
  | { type: 'logout' };

function createMemoryAttemptId(): string {
  if (typeof globalThis.crypto?.randomUUID === 'function') {
    return globalThis.crypto.randomUUID();
  }
  if (typeof globalThis.crypto?.getRandomValues === 'function') {
    const bytes = new Uint8Array(16);
    globalThis.crypto.getRandomValues(bytes);
    return Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
  }
  return `att_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 12)}`;
}

function isAmbiguousTransportError(err: unknown): boolean {
  if (!(err instanceof ApiError)) return false;
  return (
    err.status === 0 ||
    err.code === 'network_error' ||
    err.status === 408 ||
    err.code === 'request_timeout' ||
    err.code === 'http_408' ||
    err.status === 502 ||
    err.code === 'http_502' ||
    err.status === 503 ||
    err.code === 'http_503' ||
    err.status === 504 ||
    err.code === 'http_504'
  );
}

interface AuthContextValue {
  user: UserView | null;
  status: AuthStatus;
  authPhase: AuthPhase;
  loading: boolean;
  sessionError: string | null;
  suspendedReason: string | null;
  deactivatedReason?: string | null;
  adminMfaEnrollmentRequired?: boolean;
  googleOAuthEnabled?: boolean;
  mfaPending?: boolean;
  kioskLockedEventId: string | null;
  setKioskLockedEventId: (eventId: string | null) => void;
  isAdmin: boolean;
  login: (email: string, password: string) => Promise<LoginFlowOutcome>;
  completeMfaLogin: (params: {
    mfaChallengeToken?: string;
    code?: string;
    recoveryCode?: string;
  }) => Promise<UserView>;
  completePasskeyLogin: (response: LoginResponse) => UserView;
  reconcilePasskeyLogin: (attemptId: string, err: unknown) => Promise<UserView>;
  register: (params: {
    email: string;
    password: string;
    name: string;
    subscribe_event_announcements: boolean;
  }) => Promise<MessageResponse>;
  logout: (options?: unknown) => Promise<void>;
  logoutAll: () => Promise<void>;
  refreshUser: (options?: { forceRefresh?: boolean }) => Promise<UserView | null>;
  setUserDirectly: (user: UserView | null) => void;
  clearSuspendedFlag: () => void;
  clearDeactivatedFlag?: () => void;
}

const AuthContext = createContext<AuthContextValue | null>(null);

export function AuthProvider({ children }: { children: ReactNode }) {
  const [user, setUser] = useState<UserView | null>(null);
  const [status, setStatus] = useState<AuthStatus>('loading');
  const [authPhase, setAuthPhase] = useState<AuthPhase>('initializing');
  const [sessionError, setSessionError] = useState<string | null>(null);
  const [suspendedReason, setSuspendedReason] = useState<string | null>(null);
  const [deactivatedReason, setDeactivatedReason] = useState<string | null>(null);
  const [adminMfaEnrollmentRequired, setAdminMfaEnrollmentRequired] = useState(false);
  const [googleOAuthEnabled, setGoogleOAuthEnabled] = useState(false);
  const [mfaPendingFromBootstrap, setMfaPendingFromBootstrap] = useState(false);
  const [kioskLockedEventId, setKioskLockedEventId] = useState<string | null>(null);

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
    // Registration drafts belong to one account: drop them when the session ends or changes owner.
    if (userRef.current && userRef.current.id !== nextUser?.id) clearAllRegistrationDrafts();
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
    if (nextUser) {
      setMfaPendingFromBootstrap(false);
    } else {
      setKioskLockedEventId(null);
    }
    setStatus(nextUser ? 'authenticated' : 'unauthenticated');
    setAuthPhase(nextUser ? 'authenticated' : 'guest');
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
    clearAllRegistrationDrafts();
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

  const refreshUser = useCallback(
    async (options?: { forceRefresh?: boolean }): Promise<UserView | null> => {
      activeMeAbortRef.current?.abort();
      const controller = new AbortController();
      activeMeAbortRef.current = controller;
      const requestEpoch = ++stateEpochRef.current;

      try {
        const boot = await bootstrapAuth({
          forceRefresh: options?.forceRefresh,
          signal: controller.signal,
        });
        if (controller.signal.aborted || stateEpochRef.current !== requestEpoch) {
          return null;
        }
        if (typeof boot.google_oauth_enabled === 'boolean') {
          setGoogleOAuthEnabled(boot.google_oauth_enabled);
        }
        if (!boot.authenticated || !boot.user) {
          purgeLegacyAuthStorage();
          clearAvatarCache();
          clearPendingAvatarAttempt();
          triggerOfflineCheckInClear();
          updateSessionError(null);
          applyUserState(null);
          if (boot.mfa_pending) {
            setMfaPendingFromBootstrap(true);
            setAuthPhase('verifying_mfa');
          } else {
            setMfaPendingFromBootstrap(false);
          }
          return null;
        }
        const me = boot.user;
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
        setKioskLockedEventId(boot.kiosk_locked_event_id ?? null);
        setSuspendedReason(null);
        setDeactivatedReason(null);
        return me;
      } catch (err) {
        if (
          isAbortError(err) ||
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
          setAuthPhase('authenticated');
          return userRef.current;
        }
        const message =
          err instanceof ApiError
            ? getFriendlyErrorMessage(err)
            : 'Could not reach the server to check your session.';
        updateSessionError(message);
        setAuthPhase('error');
        setStatus('unauthenticated');
        return null;
      } finally {
        if (activeMeAbortRef.current === controller) {
          activeMeAbortRef.current = null;
        }
      }
    },
    [applyUserState, updateSessionError],
  );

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
        invalidateCsrfEpoch();
        clearAvatarCache();
        void refreshUser({ forceRefresh: true });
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

  const reconcileAttemptSession = useCallback(
    async (attemptId: string, originalErr: unknown): Promise<UserView> => {
      setAuthPhase('recovering_session');
      try {
        const boot = await bootstrapAuth({
          forceRefresh: true,
          attemptId,
          retryOptions: {
            maxAttempts: 2,
            initialBackoffMs: 400,
            backoffMultiplier: 2,
            jitterMaxMs: 200,
            attemptTimeoutMs: 5_000,
            overallDeadlineMs: 10_000,
          },
        });
        if (boot.authenticated && boot.user && boot.attempt_matched === true) {
          cancelPendingMeFetch();
          clearAvatarCache();
          advanceSessionCsrfEpoch(boot.csrf_token);
          applyUserState(boot.user);
          postAuthBroadcast({ type: 'login', userId: boot.user.id });
          return boot.user;
        }
        if (!boot.authenticated) {
          if (boot.mfa_pending) {
            setAuthPhase('verifying_mfa');
          } else {
            setAuthPhase('guest');
          }
          if (boot.mfa_pending || isAmbiguousTransportError(originalErr)) {
            throw new ApiError({
              status: originalErr instanceof ApiError ? originalErr.status : 408,
              code: 'auth_outcome_uncertain',
              description:
                'Your connection was interrupted while signing in and we could not confirm whether authentication completed. Check sign-in status before trying again.',
            });
          }
          throw originalErr;
        }
        setAuthPhase('error');
        throw new ApiError({
          status: originalErr instanceof ApiError ? originalErr.status : 408,
          code: 'auth_outcome_uncertain',
          description:
            'Your connection dropped while signing in and we could not confirm whether authentication completed. Check sign-in status or try again.',
        });
      } catch (recoveryErr) {
        if (recoveryErr === originalErr) {
          throw originalErr;
        }
        if (recoveryErr instanceof ApiError && recoveryErr.code === 'auth_outcome_uncertain') {
          throw recoveryErr;
        }
        if (
          recoveryErr instanceof ApiError &&
          (recoveryErr.status === 404 || recoveryErr.status === 405)
        ) {
          setAuthPhase('guest');
          throw originalErr;
        }
        setAuthPhase('error');
        throw new ApiError({
          status: originalErr instanceof ApiError ? originalErr.status : 408,
          code: 'auth_outcome_uncertain',
          description:
            'Your connection was interrupted while signing in and your session status could not be confirmed. Refresh or try signing in again.',
        });
      }
    },
    [applyUserState, cancelPendingMeFetch, postAuthBroadcast],
  );

  const login = useCallback(
    async (email: string, password: string): Promise<LoginFlowOutcome> => {
      setSuspendedReason(null);
      setDeactivatedReason(null);
      updateSessionError(null);
      setAuthPhase('authenticating');
      const attemptId = createMemoryAttemptId();
      try {
        const data = await apiFetch<LoginOutcomeResponse>('/api/v1/auth/login', {
          method: 'POST',
          body: { email: email.trim(), password },
          headers: { 'X-Login-Attempt-Id': attemptId },
          timeoutMs: LOGIN_OPERATION_TIMEOUT_MS,
          skipAuthRedirect: true,
        });
        if ('status' in data && data.status === 'mfa_required') {
          setAuthPhase('verifying_mfa');
          return {
            status: 'mfa_required',
            mfaChallengeToken: data.mfa_challenge_token,
            expiresIn: data.expires_in,
          };
        }
        cancelPendingMeFetch();
        clearAvatarCache();
        if (data.csrf_token) {
          advanceSessionCsrfEpoch(data.csrf_token);
        }
        applyUserState(data.user);
        postAuthBroadcast({ type: 'login', userId: data.user.id });
        return { status: 'authenticated', user: data.user };
      } catch (err) {
        if (isAmbiguousTransportError(err)) {
          const recoveredUser = await reconcileAttemptSession(attemptId, err);
          return { status: 'authenticated', user: recoveredUser };
        }
        setAuthPhase('guest');
        throw err;
      }
    },
    [
      applyUserState,
      cancelPendingMeFetch,
      postAuthBroadcast,
      reconcileAttemptSession,
      updateSessionError,
    ],
  );

  const completeMfaLogin = useCallback(
    async (params: {
      mfaChallengeToken?: string;
      code?: string;
      recoveryCode?: string;
    }): Promise<UserView> => {
      setSuspendedReason(null);
      setDeactivatedReason(null);
      setAuthPhase('verifying_mfa');
      const attemptId = createMemoryAttemptId();
      try {
        const body: Record<string, string | null> = {
          code: params.code ?? null,
          recovery_code: params.recoveryCode ?? null,
        };
        if (params.mfaChallengeToken) {
          body.mfa_challenge_token = params.mfaChallengeToken;
        }
        const data = await apiFetch<LoginResponse>('/api/v1/auth/login/mfa', {
          method: 'POST',
          body,
          headers: { 'X-Login-Attempt-Id': attemptId },
          timeoutMs: LOGIN_OPERATION_TIMEOUT_MS,
          skipAuthRedirect: true,
        });
        cancelPendingMeFetch();
        clearAvatarCache();
        if (data.csrf_token) {
          advanceSessionCsrfEpoch(data.csrf_token);
        }
        applyUserState(data.user);
        postAuthBroadcast({ type: 'login', userId: data.user.id });
        return data.user;
      } catch (err) {
        if (isAmbiguousTransportError(err)) {
          return await reconcileAttemptSession(attemptId, err);
        }
        setAuthPhase('verifying_mfa');
        throw err;
      }
    },
    [applyUserState, cancelPendingMeFetch, postAuthBroadcast, reconcileAttemptSession],
  );

  const completePasskeyLogin = useCallback(
    (data: LoginResponse): UserView => {
      setSuspendedReason(null);
      setDeactivatedReason(null);
      updateSessionError(null);
      cancelPendingMeFetch();
      clearAvatarCache();
      if (data.csrf_token) {
        advanceSessionCsrfEpoch(data.csrf_token);
      }
      applyUserState(data.user);
      postAuthBroadcast({ type: 'login', userId: data.user.id });
      return data.user;
    },
    [applyUserState, cancelPendingMeFetch, postAuthBroadcast, updateSessionError],
  );

  const reconcilePasskeyLogin = useCallback(
    async (attemptId: string, err: unknown): Promise<UserView> => {
      if (isAmbiguousTransportError(err)) {
        return await reconcileAttemptSession(attemptId, err);
      }
      throw err;
    },
    [reconcileAttemptSession],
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
      authPhase,
      loading: status === 'loading',
      sessionError,
      suspendedReason,
      deactivatedReason,
      adminMfaEnrollmentRequired,
      googleOAuthEnabled,
      mfaPending: mfaPendingFromBootstrap || authPhase === 'verifying_mfa',
      kioskLockedEventId,
      setKioskLockedEventId,
      isAdmin: user?.role === 'admin',
      login,
      completeMfaLogin,
      completePasskeyLogin,
      reconcilePasskeyLogin,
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
      authPhase,
      sessionError,
      suspendedReason,
      deactivatedReason,
      adminMfaEnrollmentRequired,
      googleOAuthEnabled,
      mfaPendingFromBootstrap,
      kioskLockedEventId,
      login,
      completeMfaLogin,
      completePasskeyLogin,
      reconcilePasskeyLogin,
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
