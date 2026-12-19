import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from 'react';
import { flushSync } from 'react-dom';
import { AccountTransitionOverlay } from '../components/auth/AccountTransitionOverlay';
import { hasActiveUnsavedChanges } from '../hooks/useUnsavedChangesGuard';
import {
  ANONYMOUS_ACCOUNT_CONTEXT,
  applyBootstrapIdentity,
  beginAccountIdentityLifecycle,
  currentDocumentPath,
  getCurrentAccountContext,
  hardNavigate,
  releaseAccountIdentityWaiters,
} from '../lib/accountContext';
import { apiFetch, ApiError, setAdminMfaRequiredHandler } from '../lib/api';
import {
  clearAvatarCache,
  clearPendingAvatarAttempt,
  revokeUserPreviousAvatar,
  setAvatarAuthUser,
} from '../lib/avatarCache';
import {
  advanceSessionCsrfEpoch,
  bootstrapAuth,
  clearCsrfToken,
  invalidateCsrfEpoch,
  type BootstrapAuthResult,
} from '../lib/csrf';
import { getFriendlyErrorMessage } from '../lib/errors';
import { eventStreamManager } from '../lib/eventStream';
import { isAbortError } from '../lib/httpRetry';
import { clearRegistrationDraftsForUser, pruneRegistrationDrafts } from '../lib/registrationDraft';
import {
  AccountContextBlockedError,
  abortInFlightGets,
  getPendingTransition,
  requestTransition,
  runSessionEndHandlers,
  setTransitionHandler,
  type AccountTransitionOutcome,
  type AccountTransitionReason,
  type SessionEndReason,
} from '../lib/requestIdentity';
import { purgeLegacyAuthStorage } from '../lib/storage';
import type {
  LoginFlowOutcome,
  LoginOutcomeResponse,
  LoginResponse,
  MessageResponse,
  MultiAccountBootstrapView,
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

/**
 * `signed_out`: the server confirmed the sign-out and local state was cleared.
 * `superseded`: the browser holds another identity; the transition handler took over and local
 * state was kept (ADR-multi-account 3.9.4).
 */
export type SignOutResult = 'signed_out' | 'superseded';

const AUTH_CHANNEL_NAME = 'eventhub-auth';
const LOGIN_OPERATION_TIMEOUT_MS = 30_000;

/**
 * Messages on `BroadcastChannel('eventhub-auth')`. The legacy `login` and `logout` are still posted
 * for tabs running an older bundle. A receiver never clears anything because of a message: every
 * valid message only starts the transition handler, whose bootstrap decides (ADR 3.9.4).
 */
type AuthBroadcastMessage =
  | { type: 'login'; userId: string }
  | { type: 'logout' }
  | { type: 'account_switched'; userId: string }
  | { type: 'signed_out'; userId: string }
  | { type: 'accounts_changed' };

const AUTH_BROADCAST_TYPES = new Set([
  'login',
  'logout',
  'account_switched',
  'signed_out',
  'accounts_changed',
]);

function isAuthBroadcastMessage(data: unknown): data is AuthBroadcastMessage {
  if (!data || typeof data !== 'object') return false;
  const message = data as { type?: unknown; userId?: unknown };
  if (typeof message.type !== 'string' || !AUTH_BROADCAST_TYPES.has(message.type)) return false;
  return message.userId === undefined || typeof message.userId === 'string';
}

interface TransitionBlock {
  userId: string;
  name: string | null;
  /** No unsaved changes: the tab reloads on its own and its content is unmounted. */
  reloading: boolean;
}

interface SyncResult {
  outcome: 'in_place' | 'reload' | 'failed' | 'superseded';
  user: UserView | null;
}

const SUPERSEDED: SyncResult = { outcome: 'superseded', user: null };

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

/** The server refused the sign-out for this tab's identity (or the tab is blocked). */
function isIdentityRefusal(err: unknown): boolean {
  if (err instanceof AccountContextBlockedError) return true;
  if (!(err instanceof ApiError)) return false;
  return (
    err.status === 401 ||
    (err.status === 409 && err.code === 'account_context_mismatch') ||
    (err.status === 403 && err.code === 'csrf_invalid')
  );
}

function signOutFailedError(cause: unknown): ApiError {
  return new ApiError({
    status: cause instanceof ApiError ? cause.status : 0,
    code: 'sign_out_failed',
    description: 'Sign-out failed, you are still signed in.',
  });
}

/**
 * Removes registration drafts of users no longer signed in on this browser (ADR 3.9.6). While
 * other accounts may still be signed in here, nothing is removed: their ids come with the
 * account list (phase 6).
 */
function pruneDraftsAfterBootstrap(boot: BootstrapAuthResult, activeUserId: string | null): void {
  const block = boot.multi_account;
  if (block?.out_of_sync) return;
  const count = block?.account_count ?? 0;
  if (count > 1 || (count === 1 && !activeUserId)) return;
  pruneRegistrationDrafts(activeUserId ? [activeUserId] : []);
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
  /** The bootstrap `multi_account` block; `null` before it arrives or from an older API. */
  multiAccount?: MultiAccountBootstrapView | null;
  /** Seconds until the current session expires, from the last bootstrap. */
  sessionExpiresIn?: number | null;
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
  /** Rejects with `sign_out_failed` when the server did not sign this tab out. */
  logout: (options?: unknown) => Promise<SignOutResult>;
  /** Sign out on every device; same rules as `logout`. */
  logoutAll: () => Promise<SignOutResult>;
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
  const [multiAccount, setMultiAccount] = useState<MultiAccountBootstrapView | null>(null);
  const [sessionExpiresIn, setSessionExpiresIn] = useState<number | null>(null);
  const [transitionBlock, setTransitionBlock] = useState<TransitionBlock | null>(null);

  const userRef = useRef<UserView | null>(null);
  const sessionErrorRef = useRef<string | null>(null);
  const stateEpochRef = useRef(0);
  const activeMeAbortRef = useRef<AbortController | null>(null);
  const authChannelRef = useRef<BroadcastChannel | null>(null);
  const latestSyncRef = useRef<Promise<SyncResult> | null>(null);
  const transitionBlockRef = useRef<TransitionBlock | null>(null);

  // A new page lifecycle: mutations wait for this provider's first bootstrap (ADR 3.9.1, 3.9.2).
  useLayoutEffect(() => {
    beginAccountIdentityLifecycle();
  }, []);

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
    // Registration drafts are no longer deleted here: they are keyed by user and pruned after
    // each bootstrap (ADR-multi-account 3.9.6).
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

  /**
   * The browser now holds another account than the one this page was built for: cover the page,
   * stop its traffic and reload, unless a form has unsaved changes (ADR-multi-account 3.9.3).
   */
  const enterBlockedReload = useCallback((serverUser: UserView) => {
    const keepContent = hasActiveUnsavedChanges();
    const block: TransitionBlock = {
      userId: serverUser.id,
      name: serverUser.name ?? null,
      reloading: !keepContent,
    };
    transitionBlockRef.current = block;
    flushSync(() => {
      setTransitionBlock(block);
    });
    eventStreamManager.suspend();
    abortInFlightGets();
    if (!keepContent) {
      hardNavigate(currentDocumentPath());
    }
  }, []);

  /** The browser is back on an identity this page may render: unblock in place. */
  const leaveBlockedState = useCallback(() => {
    if (!transitionBlockRef.current) return;
    transitionBlockRef.current = null;
    setTransitionBlock(null);
    eventStreamManager.resume();
  }, []);

  /** Signed-out UI in place; session-end handlers start before the state is applied (D12). */
  const applySignedOutState = useCallback(
    (reason: SessionEndReason, options?: { clearCsrf?: boolean }) => {
      const previousUserId = userRef.current?.id ?? null;
      if (options?.clearCsrf) clearCsrfToken();
      purgeLegacyAuthStorage();
      clearAvatarCache();
      clearPendingAvatarAttempt(previousUserId ?? undefined);
      void runSessionEndHandlers({ reason, userId: previousUserId });
      updateSessionError(null);
      applyUserState(null);
    },
    [applyUserState, updateSessionError],
  );

  const adoptSignedInUser = useCallback(
    (nextUser: UserView, csrfToken?: string | null): boolean => {
      cancelPendingMeFetch();
      clearAvatarCache();
      if (csrfToken) {
        advanceSessionCsrfEpoch(csrfToken);
      }
      if (applyBootstrapIdentity(nextUser.id) === 'reload') {
        enterBlockedReload(nextUser);
        return false;
      }
      leaveBlockedState();
      applyUserState(nextUser);
      return true;
    },
    [applyUserState, cancelPendingMeFetch, enterBlockedReload, leaveBlockedState],
  );

  const setUserDirectly = useCallback(
    (nextUser: UserView | null) => {
      cancelPendingMeFetch();
      updateSessionError(null);
      if (!nextUser) {
        clearAvatarCache();
        applyUserState(null);
        return;
      }
      if (applyBootstrapIdentity(nextUser.id) === 'reload') {
        enterBlockedReload(nextUser);
        return;
      }
      applyUserState(nextUser);
    },
    [applyUserState, cancelPendingMeFetch, enterBlockedReload, updateSessionError],
  );

  const applyBootstrapResult = useCallback(
    (boot: BootstrapAuthResult): SyncResult => {
      if (typeof boot.google_oauth_enabled === 'boolean') {
        setGoogleOAuthEnabled(boot.google_oauth_enabled);
      }
      setMultiAccount(boot.multi_account ?? null);
      if (!boot.authenticated || !boot.user) {
        applyBootstrapIdentity(ANONYMOUS_ACCOUNT_CONTEXT);
        leaveBlockedState();
        setSessionExpiresIn(null);
        pruneDraftsAfterBootstrap(boot, null);
        applySignedOutState('session_ended');
        if (boot.mfa_pending) {
          setMfaPendingFromBootstrap(true);
          setAuthPhase('verifying_mfa');
        } else {
          setMfaPendingFromBootstrap(false);
        }
        return { outcome: 'in_place', user: null };
      }
      const me = boot.user;
      if (applyBootstrapIdentity(me.id) === 'reload') {
        enterBlockedReload(me);
        return { outcome: 'reload', user: null };
      }
      leaveBlockedState();
      setSessionExpiresIn(boot.session_expires_in ?? null);
      if (me.status === 'suspended') {
        pruneDraftsAfterBootstrap(boot, null);
        applySignedOutState('suspended', { clearCsrf: true });
        setDeactivatedReason(null);
        setSuspendedReason('Your account is suspended.');
        return { outcome: 'in_place', user: null };
      }
      if (me.status === 'deactivated') {
        pruneDraftsAfterBootstrap(boot, null);
        applySignedOutState('deactivated', { clearCsrf: true });
        setSuspendedReason(null);
        setDeactivatedReason('This account is deactivated.');
        return { outcome: 'in_place', user: null };
      }
      pruneDraftsAfterBootstrap(boot, me.id);
      updateSessionError(null);
      applyUserState(me);
      setKioskLockedEventId(boot.kiosk_locked_event_id ?? null);
      setSuspendedReason(null);
      setDeactivatedReason(null);
      return { outcome: 'in_place', user: me };
    },
    [applySignedOutState, applyUserState, enterBlockedReload, leaveBlockedState, updateSessionError],
  );

  const applyBootstrapError = useCallback(
    (err: unknown): SyncResult => {
      // A failed first bootstrap releases waiting requests into the session-error state.
      releaseAccountIdentityWaiters();
      if (err instanceof ApiError && err.code === 'account_suspended') {
        applySignedOutState('suspended', { clearCsrf: true });
        setDeactivatedReason(null);
        setSuspendedReason('Your account is suspended.');
        return { outcome: 'failed', user: null };
      }
      if (err instanceof ApiError && err.code === 'account_deactivated') {
        applySignedOutState('deactivated', { clearCsrf: true });
        setSuspendedReason(null);
        setDeactivatedReason('This account is deactivated.');
        return { outcome: 'failed', user: null };
      }
      if (err instanceof ApiError && (err.status === 401 || err.status === 403)) {
        applySignedOutState('session_ended', { clearCsrf: true });
        return { outcome: 'failed', user: null };
      }

      // Transient network or 5xx error: preserve any existing authenticated user and avoid
      // concluding the session expired on a temporary outage.
      if (userRef.current) {
        setStatus('authenticated');
        setAuthPhase('authenticated');
        return { outcome: 'failed', user: userRef.current };
      }
      const message =
        err instanceof ApiError
          ? getFriendlyErrorMessage(err)
          : 'Could not reach the server to check your session.';
      updateSessionError(message);
      setAuthPhase('error');
      setStatus('unauthenticated');
      return { outcome: 'failed', user: null };
    },
    [applySignedOutState, updateSessionError],
  );

  /** One bootstrap, applied through the identity table; a newer run supersedes it. */
  const runBootstrapSync = useCallback(
    (options?: { forceRefresh?: boolean }): Promise<SyncResult> => {
      activeMeAbortRef.current?.abort();
      const controller = new AbortController();
      activeMeAbortRef.current = controller;
      const requestEpoch = ++stateEpochRef.current;

      const flight = (async (): Promise<SyncResult> => {
        try {
          const boot = await bootstrapAuth({
            forceRefresh: options?.forceRefresh,
            signal: controller.signal,
          });
          if (controller.signal.aborted || stateEpochRef.current !== requestEpoch) {
            return SUPERSEDED;
          }
          return applyBootstrapResult(boot);
        } catch (err) {
          if (
            isAbortError(err) ||
            controller.signal.aborted ||
            stateEpochRef.current !== requestEpoch
          ) {
            return SUPERSEDED;
          }
          return applyBootstrapError(err);
        } finally {
          if (activeMeAbortRef.current === controller) {
            activeMeAbortRef.current = null;
          }
        }
      })();
      latestSyncRef.current = flight;
      return flight;
    },
    [applyBootstrapError, applyBootstrapResult],
  );

  const refreshUser = useCallback(
    async (options?: { forceRefresh?: boolean }): Promise<UserView | null> => {
      const result = await runBootstrapSync(options);
      return result.outcome === 'superseded' ? null : result.user;
    },
    [runBootstrapSync],
  );

  /**
   * Single-flight transition handler (ADR-multi-account 3.9.3): a forced bootstrap applied with
   * the identity table, so the page follows the server in place or blocks and reloads. A focus
   * or visibility refresh keeps the cached CSRF token, as the plain revalidation did before.
   */
  const handleAccountTransition = useCallback(
    async (reason: AccountTransitionReason): Promise<AccountTransitionOutcome> => {
      const revalidateOnly = reason === 'focus';
      if (!revalidateOnly) invalidateCsrfEpoch();
      let flight = runBootstrapSync({ forceRefresh: !revalidateOnly });
      for (let hop = 0; hop < 4; hop += 1) {
        const result = await flight;
        if (result.outcome !== 'superseded') {
          return result.outcome === 'failed' ? 'failed' : result.outcome;
        }
        const latest = latestSyncRef.current;
        if (!latest || latest === flight) return 'failed';
        flight = latest;
      }
      return 'failed';
    },
    [runBootstrapSync],
  );

  useEffect(() => {
    setTransitionHandler((reason) => handleAccountTransition(reason));
    return () => {
      setTransitionHandler(null);
    };
  }, [handleAccountTransition]);

  useEffect(() => {
    setAdminMfaRequiredHandler(() => {
      setAdminMfaEnrollmentRequired(true);
    });
    return () => {
      setAdminMfaRequiredHandler(null);
    };
  }, []);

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
    const refreshOnReturn = () => {
      if (userRef.current || sessionErrorRef.current || transitionBlockRef.current) {
        void requestTransition('focus');
      }
    };
    const handleVisibility = () => {
      if (document.visibilityState === 'visible') {
        refreshOnReturn();
      }
    };
    window.addEventListener('focus', refreshOnReturn);
    window.addEventListener('online', refreshOnReturn);
    document.addEventListener('visibilitychange', handleVisibility);
    return () => {
      window.removeEventListener('focus', refreshOnReturn);
      window.removeEventListener('online', refreshOnReturn);
      document.removeEventListener('visibilitychange', handleVisibility);
    };
  }, []);

  useEffect(() => {
    if (typeof BroadcastChannel === 'undefined') return;
    const channel = new BroadcastChannel(AUTH_CHANNEL_NAME);
    authChannelRef.current = channel;
    const onMessage = (event: MessageEvent<unknown>) => {
      // Nothing is cleared because of a message; the server's answer decides (ADR 3.9.4).
      if (!isAuthBroadcastMessage(event.data)) return;
      void requestTransition('broadcast');
    };
    channel.addEventListener('message', onMessage);
    return () => {
      if (authChannelRef.current === channel) {
        authChannelRef.current = null;
      }
      channel.removeEventListener('message', onMessage);
      channel.close();
    };
  }, []);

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
          setMultiAccount(boot.multi_account ?? null);
          adoptSignedInUser(boot.user, boot.csrf_token);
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
    [adoptSignedInUser, postAuthBroadcast],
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
        adoptSignedInUser(data.user, data.csrf_token);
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
    [adoptSignedInUser, postAuthBroadcast, reconcileAttemptSession, updateSessionError],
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
        adoptSignedInUser(data.user, data.csrf_token);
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
    [adoptSignedInUser, postAuthBroadcast, reconcileAttemptSession],
  );

  const completePasskeyLogin = useCallback(
    (data: LoginResponse): UserView => {
      setSuspendedReason(null);
      setDeactivatedReason(null);
      updateSessionError(null);
      adoptSignedInUser(data.user, data.csrf_token);
      postAuthBroadcast({ type: 'login', userId: data.user.id });
      return data.user;
    },
    [adoptSignedInUser, postAuthBroadcast, updateSessionError],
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

  /** The server confirmed that this tab's identity is signed out: clear, then tell other tabs. */
  const finishConfirmedSignOut = useCallback(
    (userId: string | null) => {
      cancelPendingMeFetch();
      clearCsrfToken();
      purgeLegacyAuthStorage();
      clearAvatarCache();
      clearPendingAvatarAttempt(userId ?? undefined);
      void runSessionEndHandlers({ reason: 'signed_out', userId });
      if (userId) clearRegistrationDraftsForUser(userId);
      applyBootstrapIdentity(ANONYMOUS_ACCOUNT_CONTEXT);
      leaveBlockedState();
      setSessionExpiresIn(null);
      updateSessionError(null);
      applyUserState(null);
      if (userId) postAuthBroadcast({ type: 'signed_out', userId });
      postAuthBroadcast({ type: 'logout' });
    },
    [applyUserState, cancelPendingMeFetch, leaveBlockedState, postAuthBroadcast, updateSessionError],
  );

  /**
   * Posts a sign-out and clears local state only once the server confirmed it: a 2xx, or a
   * refusal whose forced bootstrap shows this tab's identity signed out. When the browser holds
   * another identity the transition handler takes over and nothing is cleared or broadcast.
   */
  const signOutVia = useCallback(
    async (path: string): Promise<SignOutResult> => {
      const userId = userRef.current?.id ?? null;
      try {
        await apiFetch<void>(path, {
          method: 'POST',
          skipAuthRedirect: true,
          retryOnTransient: false,
        });
      } catch (err) {
        if (!isIdentityRefusal(err)) {
          throw signOutFailedError(err);
        }
        const outcome = await (getPendingTransition() ?? requestTransition('sign_out_refused'));
        const current = getCurrentAccountContext();
        if (outcome === 'in_place' && current === ANONYMOUS_ACCOUNT_CONTEXT) {
          finishConfirmedSignOut(userId);
          return 'signed_out';
        }
        if (outcome === 'reload' || (outcome === 'in_place' && current !== null && current !== userId)) {
          return 'superseded';
        }
        throw signOutFailedError(err);
      }
      finishConfirmedSignOut(userId);
      return 'signed_out';
    },
    [finishConfirmedSignOut],
  );

  const logout = useCallback(
    async (options?: unknown): Promise<SignOutResult> => {
      const localOnly =
        typeof options === 'object' &&
        options !== null &&
        'localOnly' in options &&
        (options as { localOnly?: unknown }).localOnly === true;
      if (localOnly) {
        // The caller's own server call already ended the session (account deactivation).
        finishConfirmedSignOut(userRef.current?.id ?? null);
        return 'signed_out';
      }
      return signOutVia('/api/v1/auth/logout');
    },
    [finishConfirmedSignOut, signOutVia],
  );

  const logoutAll = useCallback(() => signOutVia('/api/v1/auth/logout-all'), [signOutVia]);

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
      multiAccount,
      sessionExpiresIn,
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
      multiAccount,
      sessionExpiresIn,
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

  return (
    <AuthContext.Provider value={value}>
      {/* A tab about to reload as another account keeps none of the previous account's page. */}
      {transitionBlock?.reloading ? null : children}
      {transitionBlock ? (
        <AccountTransitionOverlay
          accountName={transitionBlock.name}
          reloading={transitionBlock.reloading}
        />
      ) : null}
    </AuthContext.Provider>
  );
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
