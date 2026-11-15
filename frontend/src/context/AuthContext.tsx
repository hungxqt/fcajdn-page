import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from 'react';
import { apiFetch, ApiError, setUnauthorizedHandler } from '../lib/api';
import { clearSession, loadSession, saveSession } from '../lib/storage';
import type { LoginResponse, MessageResponse, UserView } from '../types/api';

interface AuthContextValue {
  user: UserView | null;
  loading: boolean;
  suspendedReason: string | null;
  isAdmin: boolean;
  login: (email: string, password: string) => Promise<UserView>;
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
}

const AuthContext = createContext<AuthContextValue | null>(null);

export function AuthProvider({ children }: { children: ReactNode }) {
  const [user, setUser] = useState<UserView | null>(null);
  const [loading, setLoading] = useState<boolean>(() => Boolean(loadSession()));
  const [suspendedReason, setSuspendedReason] = useState<string | null>(null);

  const logout = useCallback(() => {
    clearSession();
    setUser(null);
  }, []);

  const refreshUser = useCallback(async (): Promise<UserView | null> => {
    const session = loadSession();
    if (!session) {
      setUser(null);
      setLoading(false);
      return null;
    }
    try {
      const me = await apiFetch<UserView>('/api/v1/me', { skipAuthRedirect: true });
      if (me.status === 'suspended') {
        clearSession();
        setUser(null);
        setSuspendedReason('Tài khoản của bạn đã bị tạm khóa.');
        return null;
      }
      setUser(me);
      setSuspendedReason(null);
      return me;
    } catch (err) {
      if (err instanceof ApiError && err.code === 'account_suspended') {
        clearSession();
        setUser(null);
        setSuspendedReason(err.description);
        return null;
      }
      if (err instanceof ApiError && (err.status === 401 || err.status === 403)) {
        clearSession();
        setUser(null);
      }
      return null;
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    setUnauthorizedHandler(() => {
      setUser(null);
    });
    return () => setUnauthorizedHandler(null);
  }, []);

  useEffect(() => {
    if (!loadSession()) return;
    let active = true;
    apiFetch<UserView>('/api/v1/me', { skipAuthRedirect: true })
      .then((me) => {
        if (!active) return;
        if (me.status === 'suspended') {
          clearSession();
          setUser(null);
          setSuspendedReason('Tài khoản của bạn đã bị tạm khóa.');
          return;
        }
        setUser(me);
        setSuspendedReason(null);
      })
      .catch((err) => {
        if (!active) return;
        if (err instanceof ApiError && err.code === 'account_suspended') {
          clearSession();
          setUser(null);
          setSuspendedReason(err.description);
        } else if (err instanceof ApiError && (err.status === 401 || err.status === 403)) {
          clearSession();
          setUser(null);
        }
      })
      .finally(() => {
        if (active) setLoading(false);
      });
    return () => {
      active = false;
    };
  }, []);

  const login = useCallback(async (email: string, password: string): Promise<UserView> => {
    setSuspendedReason(null);
    const data = await apiFetch<LoginResponse>('/api/v1/auth/login', {
      method: 'POST',
      body: { email: email.trim(), password },
      skipAuthRedirect: true,
    });
    saveSession(data.access_token, data.expires_in);
    setUser(data.user);
    return data.user;
  }, []);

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
      clearSession();
      setUser(null);
    }
  }, []);

  const clearSuspendedFlag = useCallback(() => {
    setSuspendedReason(null);
  }, []);

  const value = useMemo<AuthContextValue>(
    () => ({
      user,
      loading,
      suspendedReason,
      isAdmin: user?.role === 'admin',
      login,
      register,
      logout,
      logoutAll,
      refreshUser,
      setUserDirectly: setUser,
      clearSuspendedFlag,
    }),
    [user, loading, suspendedReason, login, register, logout, logoutAll, refreshUser, clearSuspendedFlag],
  );

  return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>;
}

// eslint-disable-next-line react-refresh/only-export-components
export function useAuth(): AuthContextValue {
  const ctx = useContext(AuthContext);
  if (!ctx) {
    throw new Error('useAuth must be used inside AuthProvider');
  }
  return ctx;
}
