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
} from '../lib/api';
import {
  clearAvatarCache,
  clearPendingAvatarAttempt,
  revokeUserPreviousAvatar,
  setAvatarUnauthorizedHandler,
} from '../lib/avatarCache';
import { clearSession, loadSession, saveSession } from '../lib/storage';
import { getCurrentLocale, translate } from '../i18n/localeStore';
import type {
  LoginFlowOutcome,
  LoginOutcomeResponse,
  LoginResponse,
  MessageResponse,
  UserView,
} from '../types/api';

interface AuthContextValue {
  user: UserView | null;
  loading: boolean;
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
  register: (params: {
    email: string;
    password: string;
    name: string;
    subscribe_event_announcements: boolean;
  }) => Promise<MessageResponse>;
  logout: () => void;
  logoutAll: () => Promise<void>;
  refreshUser: () => Promise<UserView | null>;
  setUserDirectly: (user: UserView | null) => void;
  clearSuspendedFlag: () => void;
  clearDeactivatedFlag?: () => void;
}

const AuthContext = createContext<AuthContextValue | null>(null);

export function AuthProvider({ children }: { children: ReactNode }) {
  const [user, setUser] = useState<UserView | null>(null);
  const [loading, setLoading] = useState<boolean>(() => Boolean(loadSession()));
  const [suspendedReason, setSuspendedReason] = useState<string | null>(null);
  const [deactivatedReason, setDeactivatedReason] = useState<string | null>(null);
  const [adminMfaEnrollmentRequired, setAdminMfaEnrollmentRequired] = useState(false);

  const userRef = useRef<UserView | null>(null);
  const stateEpochRef = useRef(0);
  const activeMeAbortRef = useRef<AbortController | null>(null);

  const applyUserState = useCallback((nextUser: UserView | null) => {
    const prevAvatarId = userRef.current?.avatar?.id;
    const nextAvatarId = nextUser?.avatar?.id;
    if (prevAvatarId && prevAvatarId !== nextAvatarId) {
      revokeUserPreviousAvatar(prevAvatarId, nextAvatarId);
    }
    userRef.current = nextUser;
    setUser(nextUser);
    if (!nextUser || nextUser.role !== 'admin' || nextUser.mfa_enabled) {
      setAdminMfaEnrollmentRequired(false);
    }
  }, []);

  const cancelPendingMeFetch = useCallback(() => {
    stateEpochRef.current += 1;
    activeMeAbortRef.current?.abort();
    activeMeAbortRef.current = null;
  }, []);

  const setUserDirectly = useCallback(
    (nextUser: UserView | null) => {
      cancelPendingMeFetch();
      if (!nextUser) {
        clearAvatarCache();
      }
      applyUserState(nextUser);
      setLoading(false);
    },
    [applyUserState, cancelPendingMeFetch],
  );

  const logout = useCallback(() => {
    cancelPendingMeFetch();
    clearSession();
    clearAvatarCache();
    clearPendingAvatarAttempt();
    applyUserState(null);
    setLoading(false);
  }, [applyUserState, cancelPendingMeFetch]);

  const refreshUser = useCallback(async (): Promise<UserView | null> => {
    const session = loadSession();
    if (!session) {
      cancelPendingMeFetch();
      clearAvatarCache();
      applyUserState(null);
      setLoading(false);
      return null;
    }

    activeMeAbortRef.current?.abort();
    const controller = new AbortController();
    activeMeAbortRef.current = controller;
    const requestEpoch = ++stateEpochRef.current;

    try {
      const me = await apiFetch<UserView>('/api/v1/me', {
        skipAuthRedirect: true,
        signal: controller.signal,
      });
      if (controller.signal.aborted || stateEpochRef.current !== requestEpoch) {
        return null;
      }
      if (me.status === 'suspended') {
        clearSession();
        clearAvatarCache();
        clearPendingAvatarAttempt();
        applyUserState(null);
        setDeactivatedReason(null);
        setSuspendedReason(translate(getCurrentLocale(), 'auth.context.suspendedDefault'));
        return null;
      }
      if (me.status === 'deactivated') {
        clearSession();
        clearAvatarCache();
        clearPendingAvatarAttempt();
        applyUserState(null);
        setSuspendedReason(null);
        setDeactivatedReason(translate(getCurrentLocale(), 'auth.context.deactivatedDefault'));
        return null;
      }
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
        clearSession();
        clearAvatarCache();
        clearPendingAvatarAttempt();
        applyUserState(null);
        setDeactivatedReason(null);
        setSuspendedReason(err.description);
        return null;
      }
      if (err instanceof ApiError && err.code === 'account_deactivated') {
        clearSession();
        clearAvatarCache();
        clearPendingAvatarAttempt();
        applyUserState(null);
        setSuspendedReason(null);
        setDeactivatedReason(
          err.description || translate(getCurrentLocale(), 'auth.context.deactivatedFallback'),
        );
        return null;
      }
      if (err instanceof ApiError && (err.status === 401 || err.status === 403)) {
        clearSession();
        clearAvatarCache();
        applyUserState(null);
      }
      return null;
    } finally {
      if (activeMeAbortRef.current === controller) {
        activeMeAbortRef.current = null;
      }
      if (stateEpochRef.current === requestEpoch) {
        setLoading(false);
      }
    }
  }, [applyUserState, cancelPendingMeFetch]);

  useEffect(() => {
    const handleUnauthorized = () => {
      cancelPendingMeFetch();
      clearAvatarCache();
      applyUserState(null);
      setLoading(false);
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
  }, [applyUserState, cancelPendingMeFetch]);

  useEffect(() => {
    let active = true;
    if (loadSession()) {
      Promise.resolve().then(() => {
        if (active) {
          void refreshUser();
        }
      });
    }
    return () => {
      active = false;
      activeMeAbortRef.current?.abort();
      activeMeAbortRef.current = null;
      clearAvatarCache();
    };
  }, [refreshUser]);

  useEffect(() => {
    const handleFocus = () => {
      if (userRef.current && loadSession()) {
        void refreshUser();
      }
    };
    window.addEventListener('focus', handleFocus);
    return () => {
      window.removeEventListener('focus', handleFocus);
    };
  }, [refreshUser]);

  const login = useCallback(
    async (email: string, password: string): Promise<LoginFlowOutcome> => {
      setSuspendedReason(null);
      setDeactivatedReason(null);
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
      saveSession(data.access_token, data.expires_in);
      applyUserState(data.user);
      setLoading(false);
      return { status: 'authenticated', user: data.user };
    },
    [applyUserState, cancelPendingMeFetch],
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
      saveSession(data.access_token, data.expires_in);
      applyUserState(data.user);
      setLoading(false);
      return data.user;
    },
    [applyUserState, cancelPendingMeFetch],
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
      cancelPendingMeFetch();
      clearSession();
      clearAvatarCache();
      clearPendingAvatarAttempt();
      applyUserState(null);
      setLoading(false);
    }
  }, [applyUserState, cancelPendingMeFetch]);

  const clearSuspendedFlag = useCallback(() => {
    setSuspendedReason(null);
  }, []);

  const clearDeactivatedFlag = useCallback(() => {
    setDeactivatedReason(null);
  }, []);

  const value = useMemo<AuthContextValue>(
    () => ({
      user,
      loading,
      suspendedReason,
      deactivatedReason,
      adminMfaEnrollmentRequired,
      isAdmin: user?.role === 'admin',
      login,
      completeMfaLogin,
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
      loading,
      suspendedReason,
      deactivatedReason,
      adminMfaEnrollmentRequired,
      login,
      completeMfaLogin,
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
