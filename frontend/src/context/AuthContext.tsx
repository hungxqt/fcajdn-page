import {
  createContext,
  Suspense,
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from 'react';
import { flushSync } from 'react-dom';
import { AccountTransitionOverlay } from '../components/auth/AccountTransitionOverlay';
import { OfflineCheckInGuardHost } from '../components/auth/OfflineCheckInGuardHost';
import { Button } from '../components/ui/Button';
import { ConfirmDialog } from '../components/ui/ConfirmDialog';
import { toast } from '../components/ui/shadcn/toast';
import { bypassAllUnsavedChanges, hasActiveUnsavedChanges } from '../hooks/useUnsavedChangesGuard';
import {
  ANONYMOUS_ACCOUNT_CONTEXT,
  applyBootstrapIdentity,
  beginAccountIdentityLifecycle,
  currentDocumentPath,
  getBlockingAccountContext,
  getCurrentAccountContext,
  getFirstRenderedUserPid,
  hardNavigate,
  releaseAccountIdentityWaiters,
} from '../lib/accountContext';
import {
  isAccountGroupOutOfSync,
  isMultiAccountEnabled,
  listAccounts,
  logoutAllAccounts as postLogoutAllAccounts,
  noteBootstrapAccountGroupState,
  regroupAccounts as postRegroupAccounts,
  removeAccount as postRemoveAccount,
  subscribeAccountGroupSync,
  switchAccount as postSwitchAccount,
} from '../lib/accountsApi';
import {
  addAccountFields,
  apiFetch,
  ApiError,
  finishPasskeyLogin,
  setAdminMfaRequiredHandler,
} from '../lib/api';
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
import { getFriendlyErrorMessage, type StepUpAllowedMethod } from '../lib/errors';
import { eventStreamManager } from '../lib/eventStream';
import { isAbortError } from '../lib/httpRetry';
import { lazyNamed } from '../lib/lazyRoute';
import {
  afterOfflineBootstrap,
  offlineAccountOperationGuard,
  purgeRostersNotOwnedBy,
  startOfflineLifecycle,
} from '../lib/offlineBridge';
import { noteOwnerSessionExpiry, setOfflineSessionConfirmer } from '../lib/offlineSession';
import { clearRememberedAuthReturnPath } from '../lib/redirect';
import {
  clearAllRegistrationDrafts,
  clearRegistrationDraftsForUser,
  pruneRegistrationDrafts,
} from '../lib/registrationDraft';
import {
  AccountContextBlockedError,
  abortInFlightGets,
  beforeAccountOperation,
  getPendingTransition,
  registerBeforeAccountOperation,
  requestTransition,
  runSessionEndHandlers,
  setTransitionHandler,
  waitForInFlightMutations,
  type AccountTransitionOutcome,
  type AccountTransitionReason,
  type SessionEndReason,
} from '../lib/requestIdentity';
import { landingAfterSwitch } from '../lib/routeAccess';
import { purgeLegacyAuthStorage } from '../lib/storage';
import type {
  AccountListResponse,
  AccountMemberView,
  FinishPasskeyAuthenticationPayload,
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
 * `cancelled`: a guard before the operation stopped it (the offline check-in guard's Cancel) and
 * nothing was sent.
 */
export type SignOutResult = 'signed_out' | 'superseded' | 'cancelled';

/** `cancelled`: a guard before the operation stopped it and nothing was sent. */
export type SignOutAllAccountsResult = SignOutResult;

/**
 * `switched`: the tab is reloading as the target account. `returned`: the tab is back on the
 * account it was built for and unblocked in place (the overlay's "Switch back"). `reauth_required`:
 * the "Verify it's you" dialog opened. `busy`: another switch of this tab is still running.
 */
export type AccountSwitchOutcome =
  | 'switched'
  | 'returned'
  | 'cancelled'
  | 'busy'
  | 'reauth_required'
  | 'failed';

/** Add Account and member re-authentication (ADR-multi-account 3.5.1, 3.9.4). */
export interface AddAccountSignIn {
  /** The member pid to re-authenticate (`reauth_account_id`); absent when adding an account. */
  reauthAccountId?: string | null;
  /** The page the flow started from; the landing is derived from it and the new account. */
  fromPath?: string | null;
  /** The member being re-authenticated (its `privileged` flag keeps event-staff pages). */
  account?: AccountMemberView | null;
  /** Started from the transition overlay: returning to the page's first account unblocks it. */
  fromOverlay?: boolean;
}

/** "Verify it's you" / "Sign in again" for one member of this browser's list. */
export interface AccountVerificationRequest {
  member: AccountMemberView;
  /** Sign-in methods the account has (`allowed_methods` of `account_reauth_required`). */
  allowedMethods: StepUpAllowedMethod[] | null;
  fromPath?: string | null;
  fromOverlay?: boolean;
}

/** Outcome of "Check whether adding an account is possible" before add-mode credentials go out. */
export type AddAccountAvailability = 'available' | 'disabled' | 'identity_changed' | 'unreachable';

interface ConfirmRequest {
  title: string;
  description: string;
  confirmLabel: string;
  cancelLabel: string;
  resolve: (confirmed: boolean) => void;
}

interface SwitchProgress {
  accountId: string;
  name: string;
  phase: 'finishing' | 'switching';
}

const AUTH_CHANNEL_NAME = 'eventhub-auth';
// The sign-in form behind "Verify it's you" loads on demand, as the sign-in page does.
const VerifyAccountDialog = lazyNamed(
  () => import('../components/auth/VerifyAccountDialog'),
  'VerifyAccountDialog',
);
const LOGIN_OPERATION_TIMEOUT_MS = 30_000;
/** A switch waits this long for the tab's in-flight mutations ("Finishing your last change"). */
const MUTATION_DRAIN_TIMEOUT_MS = 10_000;
const RECONCILE_RETRY_OPTIONS = {
  maxAttempts: 2,
  initialBackoffMs: 400,
  backoffMultiplier: 2,
  jitterMaxMs: 200,
  attemptTimeoutMs: 5_000,
  overallDeadlineMs: 10_000,
};

function uncertainAddOutcome(originalErr: unknown): ApiError {
  return new ApiError({
    status: originalErr instanceof ApiError ? originalErr.status : 408,
    code: 'auth_outcome_uncertain',
    description:
      'Your connection was interrupted while signing in and we could not confirm whether the account was added. Check sign-in status before trying again.',
  });
}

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
  /** `paused`: another tab changed the account. `switching`: this tab switched on purpose. */
  kind: 'paused' | 'switching';
  /** The account this page was built for ("Switch back to <A>"); `null` when leaving on purpose. */
  returnToUserId: string | null;
}

interface SyncResult {
  outcome: 'in_place' | 'reload' | 'failed' | 'superseded';
  user: UserView | null;
}

const SUPERSEDED: SyncResult = { outcome: 'superseded', user: null };

/** Waits for an in-flight account entry (switch, add, re-auth) while counting it. */
async function trackAccountEntry<T>(counter: { current: number }, run: () => Promise<T>): Promise<T> {
  counter.current += 1;
  try {
    return await run();
  } finally {
    counter.current -= 1;
  }
}

/** Serializes switches across this browser's tabs with the Web Lock, where the browser has it. */
function withAccountSwitchLock<T>(run: () => Promise<T>): Promise<T> {
  const locks = typeof navigator === 'undefined' ? undefined : navigator.locks;
  if (!locks || typeof locks.request !== 'function') return run();
  return locks.request('fcaj-account-switch', run) as Promise<T>;
}

function readAllowedMethods(err: ApiError): StepUpAllowedMethod[] | null {
  const raw = err.errors?.allowed_methods;
  if (!Array.isArray(raw)) return null;
  const methods = raw.filter(
    (m): m is StepUpAllowedMethod => m === 'password' || m === 'passkey' || m === 'google_oauth',
  );
  return methods.length > 0 ? methods : null;
}

function switchErrorMessage(err: unknown, name: string): string {
  if (err instanceof ApiError && err.status === 409 && err.code === 'account_limit_reached') {
    return 'Remove an account to switch. This browser already holds the most accounts it can.';
  }
  return `Could not switch to ${name}. ${getFriendlyErrorMessage(err)}`;
}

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
 * Removes registration drafts of users no longer signed in on this browser (ADR 3.9.6). With an
 * account group the account list names every member, so it prunes instead (`refreshAccounts`).
 */
function pruneDraftsAfterBootstrap(boot: BootstrapAuthResult, activeUserId: string | null): void {
  const block = boot.multi_account;
  if (block?.out_of_sync) return;
  if (isMultiAccountEnabled(block) && (block?.account_count ?? 0) > 0) return;
  pruneRegistrationDrafts(activeUserId ? [activeUserId] : []);
}

/** The account a bootstrap shows as this browser's active one; `null`: nobody may hold a roster. */
function rosterOwnerOf(boot: BootstrapAuthResult): string | null {
  if (!boot.authenticated || !boot.user) return null;
  if (boot.user.status === 'suspended' || boot.user.status === 'deactivated') return null;
  return boot.user.id;
}

/** A stuck IndexedDB never holds the page longer than this. */
const ROSTER_PURGE_WAIT_MS = 2_000;

/**
 * ADR-multi-account 3.10.4: attendee rosters of an owner whose session ended, or who is no
 * longer the browser's active account, are purged. When this tab is leaving the account it
 * shows, the new state waits for the purge (bounded), so that account's roster is gone before
 * the new state renders; otherwise the purge runs alongside (other owners' rosters are
 * unreadable to this tab anyway) and `null` is returned. Pending check-ins are never touched.
 */
function purgeRostersBeforeApplying(boot: BootstrapAuthResult): Promise<void> | null {
  const owner = rosterOwnerOf(boot);
  const purge = purgeRostersNotOwnedBy(owner).catch(() => undefined);
  const shown = getCurrentAccountContext();
  if (shown === null || shown === ANONYMOUS_ACCOUNT_CONTEXT || shown === owner) return null;
  let timer: ReturnType<typeof setTimeout> | undefined;
  return Promise.race([
    purge,
    new Promise<void>((resolve) => {
      timer = setTimeout(resolve, ROSTER_PURGE_WAIT_MS);
    }),
  ]).finally(() => clearTimeout(timer));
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
  /** Multi-account is on and the API supports it; every multi-account entry point checks this. */
  multiAccountEnabled: boolean;
  /** No active account, but this browser still lists other accounts (the chooser applies). */
  accountChooserState: boolean;
  /** This browser's account list (memory only); `null` until loaded or without a group. */
  accounts: AccountListResponse | null;
  /** The account list lost its group token: offer "Start a new account list on this browser". */
  accountsOutOfSync: boolean;
  /** The member a switch of this tab is running for (items are disabled meanwhile). */
  switchingAccountId: string | null;
  refreshAccounts: (options?: { overlay?: boolean }) => Promise<AccountListResponse | null>;
  switchAccount: (
    member: AccountMemberView,
    options?: { fromPath?: string | null; fromOverlay?: boolean },
  ) => Promise<AccountSwitchOutcome>;
  requestAccountVerification: (
    member: AccountMemberView,
    options?: Omit<AccountVerificationRequest, 'member' | 'allowedMethods'> & {
      allowedMethods?: StepUpAllowedMethod[] | null;
    },
  ) => void;
  /** Rejects with the server error; `null` when a guard cancelled it. */
  removeAccount: (member: AccountMemberView) => Promise<{ signedOut: boolean; remaining: number } | null>;
  /** "Sign out of all accounts on this browser"; same failure rules as `logout`. */
  logoutAllAccounts: () => Promise<SignOutAllAccountsResult>;
  /** Logout Current, then whether the chooser applies (other accounts remain). */
  signOutCurrent: () => Promise<{ result: SignOutResult; chooser: boolean }>;
  /** "Start a new account list on this browser" (Regroup). */
  regroupAccounts: () => Promise<void>;
  /** A14: a fresh bootstrap before add-mode credentials are sent. */
  checkAddAccountAvailable: () => Promise<AddAccountAvailability>;
  /** Passkey finish of an add or re-auth, then the landing (the ceremony runs in the form). */
  finishPasskeyAccountEntry: (
    payload: FinishPasskeyAuthenticationPayload,
    attemptId: string,
    add: AddAccountSignIn,
  ) => Promise<UserView>;
  kioskLockedEventId: string | null;
  setKioskLockedEventId: (eventId: string | null) => void;
  isAdmin: boolean;
  /** With `add`, the sign-in adds (or re-authenticates) an account of this browser. */
  login: (email: string, password: string, add?: AddAccountSignIn) => Promise<LoginFlowOutcome>;
  completeMfaLogin: (params: {
    mfaChallengeToken?: string;
    code?: string;
    recoveryCode?: string;
    add?: AddAccountSignIn;
  }) => Promise<UserView>;
  completePasskeyLogin: (response: LoginResponse) => UserView;
  reconcilePasskeyLogin: (attemptId: string, err: unknown, add?: AddAccountSignIn) => Promise<UserView>;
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
  const [accounts, setAccounts] = useState<AccountListResponse | null>(null);
  const [accountsUnsupported, setAccountsUnsupported] = useState(false);
  const [switchProgress, setSwitchProgress] = useState<SwitchProgress | null>(null);
  const [verifyRequest, setVerifyRequest] = useState<AccountVerificationRequest | null>(null);
  const [confirmRequest, setConfirmRequest] = useState<ConfirmRequest | null>(null);
  const accountsOutOfSync = useSyncExternalStore(
    subscribeAccountGroupSync,
    isAccountGroupOutOfSync,
    isAccountGroupOutOfSync,
  );

  const userRef = useRef<UserView | null>(null);
  const sessionErrorRef = useRef<string | null>(null);
  const stateEpochRef = useRef(0);
  const activeMeAbortRef = useRef<AbortController | null>(null);
  const authChannelRef = useRef<BroadcastChannel | null>(null);
  const latestSyncRef = useRef<Promise<SyncResult> | null>(null);
  const transitionBlockRef = useRef<TransitionBlock | null>(null);
  const accountsSeqRef = useRef(0);
  const accountsKeyRef = useRef<string | null>(null);
  const accountsUnsupportedRef = useRef(false);
  const switchInFlightRef = useRef(false);
  const confirmRequestRef = useRef<ConfirmRequest | null>(null);
  /** Switches, adds and re-auths whose answer may change this browser's account (ADR 3.9.4). */
  const accountEntriesRef = useRef(0);
  /** The first applied bootstrap of this page load runs the legacy offline move (ADR 3.10.6). */
  const firstBootstrapAppliedRef = useRef(false);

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
    // This tab is already leaving for the account it switched to on purpose.
    if (transitionBlockRef.current?.kind === 'switching') return;
    // A switch, add or re-auth of this tab still waits for its answer, which decides where the
    // tab goes; no reload starts here ("Reload as …" stays the way out).
    const keepContent = hasActiveUnsavedChanges() || accountEntriesRef.current > 0;
    const block: TransitionBlock = {
      userId: serverUser.id,
      name: serverUser.name ?? null,
      reloading: !keepContent,
      kind: 'paused',
      returnToUserId: getFirstRenderedUserPid(),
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
    const block = transitionBlockRef.current;
    // A tab leaving on purpose stays covered until the new page replaces it.
    if (!block || block.kind === 'switching') return;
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

  /**
   * Loads this browser's account list (memory only). A 404 means an API without multi-account,
   * which hides every entry point for this page (ADR 3.9.7). The list names every signed-in
   * account, so it also prunes the registration drafts of accounts no longer listed (3.9.6).
   */
  const refreshAccounts = useCallback(
    async (options?: { overlay?: boolean }): Promise<AccountListResponse | null> => {
      if (accountsUnsupportedRef.current) return null;
      const seq = ++accountsSeqRef.current;
      try {
        const list = await listAccounts({ accountOverlay: options?.overlay });
        if (seq !== accountsSeqRef.current) return list;
        if (!list) {
          accountsUnsupportedRef.current = true;
          setAccountsUnsupported(true);
          setAccounts(null);
          return null;
        }
        setAccounts(list);
        pruneRegistrationDrafts(list.accounts.map((account) => account.user.id));
        return list;
      } catch (err) {
        if (seq === accountsSeqRef.current && err instanceof ApiError) {
          if (err.status === 403 && err.code === 'multi_account_disabled') {
            setMultiAccount((prev) => (prev ? { enabled: false } : prev));
            setAccounts(null);
          } else if (err.status === 401) {
            setAccounts(null);
          }
        }
        throw err;
      }
    },
    [],
  );

  /** After a bootstrap: load the list when this browser's group changed (count or identity). */
  const syncAccountsAfterBootstrap = useCallback(
    (boot: BootstrapAuthResult, identity: string) => {
      const block = boot.multi_account;
      const count =
        isMultiAccountEnabled(block) && !block?.out_of_sync ? (block?.account_count ?? 0) : 0;
      if (count === 0 || accountsUnsupportedRef.current) {
        accountsKeyRef.current = null;
        accountsSeqRef.current += 1;
        setAccounts(null);
        return;
      }
      const key = `${identity}:${count}`;
      if (accountsKeyRef.current === key) return;
      accountsKeyRef.current = key;
      void refreshAccounts().catch(() => undefined);
    },
    [refreshAccounts],
  );

  const applyBootstrapResult = useCallback(
    (boot: BootstrapAuthResult): SyncResult => {
      if (typeof boot.google_oauth_enabled === 'boolean') {
        setGoogleOAuthEnabled(boot.google_oauth_enabled);
      }
      setMultiAccount(boot.multi_account ?? null);
      noteBootstrapAccountGroupState(boot.multi_account);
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
        syncAccountsAfterBootstrap(boot, ANONYMOUS_ACCOUNT_CONTEXT);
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
      noteOwnerSessionExpiry(me.id, boot.session_expires_in);
      setKioskLockedEventId(boot.kiosk_locked_event_id ?? null);
      setSuspendedReason(null);
      setDeactivatedReason(null);
      syncAccountsAfterBootstrap(boot, me.id);
      return { outcome: 'in_place', user: me };
    },
    [
      applySignedOutState,
      applyUserState,
      enterBlockedReload,
      leaveBlockedState,
      syncAccountsAfterBootstrap,
      updateSessionError,
    ],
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

  /**
   * After a bootstrap was applied: the first one of a page load runs the legacy v1 move (ADR
   * 3.10.6); every one that shows a signed-in owner online syncs that owner's pending
   * check-ins (3.10.5). A page about to reload as another account does neither.
   */
  const afterBootstrapApplied = useCallback((boot: BootstrapAuthResult, result: SyncResult) => {
    if (result.outcome !== 'in_place') return;
    const firstOfPage = !firstBootstrapAppliedRef.current;
    firstBootstrapAppliedRef.current = true;
    afterOfflineBootstrap(boot, { firstOfPage, signedIn: result.user !== null });
  }, []);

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
          const purging = purgeRostersBeforeApplying(boot);
          if (purging) {
            await purging;
            if (controller.signal.aborted || stateEpochRef.current !== requestEpoch) {
              return SUPERSEDED;
            }
          }
          const result = applyBootstrapResult(boot);
          afterBootstrapApplied(boot, result);
          return result;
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
    [afterBootstrapApplied, applyBootstrapError, applyBootstrapResult],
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

  // Offline check-in v2 (ADR-multi-account 3.10): the guard before account operations, the
  // retention and roster checks at start and every minute, and the `online` sync trigger. All of
  // it loads on demand, only where offline data may exist.
  useEffect(() => {
    const unregisterGuard = registerBeforeAccountOperation(offlineAccountOperationGuard);
    setOfflineSessionConfirmer(async () => {
      await requestTransition('focus');
    });
    const stopLifecycle = startOfflineLifecycle();
    return () => {
      unregisterGuard();
      setOfflineSessionConfirmer(null);
      stopLifecycle();
    };
  }, []);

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
          noteOwnerSessionExpiry(boot.user.id, boot.session_expires_in);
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

  /**
   * The browser now uses `nextUser` because this tab switched to, added or re-authenticated an
   * account (ADR-multi-account 3.9.4): tell the other tabs, cover the page and reload at the
   * landing the server's answer allows. Back on the account this page was built for (the
   * overlay's "Switch back"), the page unblocks in place with its form intact.
   */
  const enterAccount = useCallback(
    (nextUser: UserView, csrfToken: string | null, add: AddAccountSignIn): 'in_place' | 'reloading' => {
      cancelPendingMeFetch();
      clearAvatarCache();
      if (csrfToken) {
        advanceSessionCsrfEpoch(csrfToken);
      }
      clearRememberedAuthReturnPath();
      postAuthBroadcast({ type: 'account_switched', userId: nextUser.id });
      postAuthBroadcast({ type: 'login', userId: nextUser.id });
      if (add.fromOverlay && nextUser.id === getFirstRenderedUserPid()) {
        applyBootstrapIdentity(nextUser.id);
        setSwitchProgress(null);
        setVerifyRequest(null);
        leaveBlockedState();
        applyUserState(nextUser);
        accountsKeyRef.current = null;
        void refreshAccounts().catch(() => undefined);
        return 'in_place';
      }
      const landing = landingAfterSwitch(
        add.fromPath ?? currentDocumentPath(),
        nextUser,
        add.account ?? null,
      );
      applyBootstrapIdentity(nextUser.id);
      const block: TransitionBlock = {
        userId: nextUser.id,
        name: nextUser.name ?? null,
        reloading: true,
        kind: 'switching',
        returnToUserId: null,
      };
      transitionBlockRef.current = block;
      flushSync(() => {
        setSwitchProgress(null);
        setVerifyRequest(null);
        setTransitionBlock(block);
      });
      eventStreamManager.suspend();
      abortInFlightGets();
      bypassAllUnsavedChanges();
      hardNavigate(landing);
      return 'reloading';
    },
    [applyUserState, cancelPendingMeFetch, leaveBlockedState, postAuthBroadcast, refreshAccounts],
  );

  /** An add-mode answer was lost in transit: the attempt id tells whether the account was added. */
  const reconcileAddAttempt = useCallback(
    async (attemptId: string, originalErr: unknown, add: AddAccountSignIn): Promise<UserView> => {
      let boot: BootstrapAuthResult;
      try {
        boot = await bootstrapAuth({
          forceRefresh: true,
          attemptId,
          retryOptions: RECONCILE_RETRY_OPTIONS,
        });
      } catch {
        throw uncertainAddOutcome(originalErr);
      }
      if (boot.authenticated && boot.user && boot.attempt_matched === true) {
        setMultiAccount(boot.multi_account ?? null);
        enterAccount(boot.user, boot.csrf_token, add);
        return boot.user;
      }
      throw uncertainAddOutcome(originalErr);
    },
    [enterAccount],
  );

  /** Password step of Add Account or of a member's re-authentication. */
  const addAccountWithPassword = useCallback(
    (email: string, password: string, add: AddAccountSignIn): Promise<LoginFlowOutcome> => {
      const attemptId = createMemoryAttemptId();
      return trackAccountEntry(accountEntriesRef, async (): Promise<LoginFlowOutcome> => {
        try {
          const data = await apiFetch<LoginOutcomeResponse>('/api/v1/auth/login', {
            method: 'POST',
            body: { email: email.trim(), password, ...addAccountFields(add) },
            headers: { 'X-Login-Attempt-Id': attemptId },
            timeoutMs: LOGIN_OPERATION_TIMEOUT_MS,
            skipAuthRedirect: true,
            accountOverlay: add.fromOverlay,
          });
          if ('status' in data && data.status === 'mfa_required') {
            return {
              status: 'mfa_required',
              mfaChallengeToken: data.mfa_challenge_token,
              expiresIn: data.expires_in,
            };
          }
          enterAccount(data.user, data.csrf_token, add);
          return { status: 'authenticated', user: data.user };
        } catch (err) {
          if (isAmbiguousTransportError(err)) {
            return { status: 'authenticated', user: await reconcileAddAttempt(attemptId, err, add) };
          }
          throw err;
        }
      });
    },
    [enterAccount, reconcileAddAttempt],
  );

  /** TOTP or recovery-code step of Add Account or re-authentication (also after Google). */
  const addAccountWithMfa = useCallback(
    (
      params: { mfaChallengeToken?: string; code?: string; recoveryCode?: string },
      add: AddAccountSignIn,
    ): Promise<UserView> => {
      const attemptId = createMemoryAttemptId();
      return trackAccountEntry(accountEntriesRef, async () => {
        try {
          const body: Record<string, string | null> = {
            code: params.code ?? null,
            recovery_code: params.recoveryCode ?? null,
            ...addAccountFields(add),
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
            accountOverlay: add.fromOverlay,
          });
          enterAccount(data.user, data.csrf_token, add);
          return data.user;
        } catch (err) {
          if (isAmbiguousTransportError(err)) {
            return reconcileAddAttempt(attemptId, err, add);
          }
          throw err;
        }
      });
    },
    [enterAccount, reconcileAddAttempt],
  );

  const finishPasskeyAccountEntry = useCallback(
    (
      payload: FinishPasskeyAuthenticationPayload,
      attemptId: string,
      add: AddAccountSignIn,
    ): Promise<UserView> =>
      trackAccountEntry(accountEntriesRef, async () => {
        try {
          const data = await finishPasskeyLogin(payload, {
            attemptId,
            add: { reauthAccountId: add.reauthAccountId, accountOverlay: add.fromOverlay },
          });
          enterAccount(data.user, data.csrf_token, add);
          return data.user;
        } catch (err) {
          if (isAmbiguousTransportError(err)) {
            return reconcileAddAttempt(attemptId, err, add);
          }
          throw err;
        }
      }),
    [enterAccount, reconcileAddAttempt],
  );

  const login = useCallback(
    async (email: string, password: string, add?: AddAccountSignIn): Promise<LoginFlowOutcome> => {
      if (add) {
        return addAccountWithPassword(email, password, add);
      }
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
        noteOwnerSessionExpiry(data.user.id, data.expires_in);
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
      addAccountWithPassword,
      adoptSignedInUser,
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
      add?: AddAccountSignIn;
    }): Promise<UserView> => {
      if (params.add) {
        return addAccountWithMfa(params, params.add);
      }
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
        noteOwnerSessionExpiry(data.user.id, data.expires_in);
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
    [addAccountWithMfa, adoptSignedInUser, postAuthBroadcast, reconcileAttemptSession],
  );

  const completePasskeyLogin = useCallback(
    (data: LoginResponse): UserView => {
      setSuspendedReason(null);
      setDeactivatedReason(null);
      updateSessionError(null);
      adoptSignedInUser(data.user, data.csrf_token);
      noteOwnerSessionExpiry(data.user.id, data.expires_in);
      postAuthBroadcast({ type: 'login', userId: data.user.id });
      return data.user;
    },
    [adoptSignedInUser, postAuthBroadcast, updateSessionError],
  );

  const reconcilePasskeyLogin = useCallback(
    async (attemptId: string, err: unknown, add?: AddAccountSignIn): Promise<UserView> => {
      if (isAmbiguousTransportError(err)) {
        return add
          ? await reconcileAddAttempt(attemptId, err, add)
          : await reconcileAttemptSession(attemptId, err);
      }
      throw err;
    },
    [reconcileAddAttempt, reconcileAttemptSession],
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
      const flag = (name: 'localOnly' | 'skipOfflineGuard') =>
        typeof options === 'object' &&
        options !== null &&
        name in options &&
        (options as Record<string, unknown>)[name] === true;
      if (flag('localOnly')) {
        // The caller's own server call already ended the session (account deactivation).
        finishConfirmedSignOut(userRef.current?.id ?? null);
        return 'signed_out';
      }
      // Logout Current, flag on or off: the offline check-in guard first (ADR 3.10.5). The kiosk
      // handles its own pending check-ins (3.10.8) and skips it.
      if (!flag('skipOfflineGuard') && !(await beforeAccountOperation({ operation: 'sign_out' }))) {
        return 'cancelled';
      }
      return signOutVia('/api/v1/auth/logout');
    },
    [finishConfirmedSignOut, signOutVia],
  );

  const logoutAll = useCallback(async (): Promise<SignOutResult> => {
    if (!(await beforeAccountOperation({ operation: 'sign_out_all_devices' }))) return 'cancelled';
    return signOutVia('/api/v1/auth/logout-all');
  }, [signOutVia]);

  /** A confirm dialog of this provider; resolves `true` on the confirming action. */
  const askConfirm = useCallback(
    (request: Omit<ConfirmRequest, 'resolve'>): Promise<boolean> =>
      new Promise<boolean>((resolve) => {
        const pending: ConfirmRequest = { ...request, resolve };
        confirmRequestRef.current = pending;
        setConfirmRequest(pending);
      }),
    [],
  );

  const settleConfirm = useCallback((confirmed: boolean) => {
    const pending = confirmRequestRef.current;
    confirmRequestRef.current = null;
    setConfirmRequest(null);
    pending?.resolve(confirmed);
  }, []);

  const requestAccountVerification = useCallback(
    (
      member: AccountMemberView,
      options?: Omit<AccountVerificationRequest, 'member' | 'allowedMethods'> & {
        allowedMethods?: StepUpAllowedMethod[] | null;
      },
    ) => {
      setVerifyRequest({
        member,
        allowedMethods: options?.allowedMethods ?? null,
        fromPath: options?.fromPath ?? null,
        fromOverlay: options?.fromOverlay === true,
      });
    },
    [],
  );

  /**
   * Switch in the menu, the chooser, Manage accounts or the overlay (ADR-multi-account 3.9.4):
   * unsaved-changes confirm, the guards before account operations, this tab's in-flight mutations,
   * then one request under the Web Lock `fcaj-account-switch`, a broadcast, the overlay and the
   * reload at the landing. A member that needs a sign-in opens "Verify it's you"; any other
   * failure keeps the current account after a confirming bootstrap.
   */
  const switchAccount = useCallback(
    async (
      member: AccountMemberView,
      options?: { fromPath?: string | null; fromOverlay?: boolean },
    ): Promise<AccountSwitchOutcome> => {
      const accountId = member.id;
      if (!accountId) return 'failed';
      if (switchInFlightRef.current) return 'busy';
      switchInFlightRef.current = true;
      const fromOverlay = options?.fromOverlay === true;
      const name = member.user.name;
      try {
        if (!fromOverlay && hasActiveUnsavedChanges()) {
          const proceed = await askConfirm({
            title: 'Switch account without saving?',
            description: `You have unsaved changes on this page. Switching to ${name} reloads the page and discards them.`,
            confirmLabel: 'Switch account',
            cancelLabel: 'Stay on page',
          });
          if (!proceed) return 'cancelled';
        }
        if (!(await beforeAccountOperation({ operation: 'switch', accountId }))) return 'cancelled';
        setSwitchProgress({ accountId, name, phase: 'finishing' });
        await waitForInFlightMutations(MUTATION_DRAIN_TIMEOUT_MS);
        setSwitchProgress({ accountId, name, phase: 'switching' });
        return await withAccountSwitchLock(() =>
          trackAccountEntry(accountEntriesRef, async (): Promise<AccountSwitchOutcome> => {
            try {
              const response = await postSwitchAccount(accountId, { accountOverlay: fromOverlay });
              const entered = enterAccount(response.user, response.csrf_token, {
                fromPath: options?.fromPath ?? null,
                account: response.account,
                fromOverlay,
              });
              return entered === 'in_place' ? 'returned' : 'switched';
            } catch (err) {
              setSwitchProgress(null);
              // Blocked meanwhile, or the browser holds another identity: the transition handler
              // and its overlay take over.
              if (err instanceof AccountContextBlockedError) return 'failed';
              if (err instanceof ApiError && err.code === 'account_context_mismatch') return 'failed';
              if (err instanceof ApiError && err.status === 403 && err.code === 'account_reauth_required') {
                requestAccountVerification(member, {
                  allowedMethods: readAllowedMethods(err),
                  fromPath: options?.fromPath ?? null,
                  fromOverlay,
                });
                return 'reauth_required';
              }
              toast.error(switchErrorMessage(err, name));
              void refreshUser({ forceRefresh: true })
                .then(() => refreshAccounts({ overlay: fromOverlay }))
                .catch(() => undefined);
              return 'failed';
            }
          }),
        );
      } finally {
        switchInFlightRef.current = false;
      }
    },
    [askConfirm, enterAccount, refreshAccounts, refreshUser, requestAccountVerification],
  );

  /** After this tab signed out: does the browser still list other accounts (chooser state)? */
  const refreshChooserState = useCallback(async (): Promise<boolean> => {
    accountsKeyRef.current = null;
    accountsSeqRef.current += 1;
    setAccounts(null);
    try {
      const boot = await bootstrapAuth({ forceRefresh: true });
      if (boot.authenticated) {
        // Someone signed in meanwhile; the transition handler applies it.
        void requestTransition('broadcast');
        return false;
      }
      setMultiAccount(boot.multi_account ?? null);
      noteBootstrapAccountGroupState(boot.multi_account);
      return isMultiAccountEnabled(boot.multi_account) && (boot.multi_account?.account_count ?? 0) > 0;
    } catch {
      return false;
    }
  }, []);

  /**
   * Logout Current from the account menu. When other accounts may remain on this browser, a
   * bootstrap decides whether the chooser applies (ADR 3.5.3, MA-T4-09); otherwise the flow and
   * its destination are today's.
   */
  const signOutCurrent = useCallback(async (): Promise<{ result: SignOutResult; chooser: boolean }> => {
    const othersMayRemain =
      isMultiAccountEnabled(multiAccount) && (multiAccount?.account_count ?? 0) > 1;
    const result = await logout();
    if (result !== 'signed_out' || !othersMayRemain) return { result, chooser: false };
    return { result, chooser: await refreshChooserState() };
  }, [logout, multiAccount, refreshChooserState]);

  /**
   * "Sign out of all accounts on this browser" (ADR 3.5.3): the server first, then every draft and
   * this tab's state, then the broadcast. When the group could not be verified (`remaining: null`)
   * and a bootstrap still reports accounts, the call is repeated once (MA-T8-13).
   */
  const logoutAllAccounts = useCallback(async (): Promise<SignOutAllAccountsResult> => {
    if (!(await beforeAccountOperation({ operation: 'sign_out_all_accounts' }))) return 'cancelled';
    const userId = userRef.current?.id ?? null;
    let response;
    try {
      response = await postLogoutAllAccounts();
    } catch (err) {
      if (!isIdentityRefusal(err)) {
        throw signOutFailedError(err);
      }
      const outcome = await (getPendingTransition() ?? requestTransition('sign_out_refused'));
      const current = getCurrentAccountContext();
      if (
        outcome === 'reload' ||
        (outcome === 'in_place' && current !== null && current !== ANONYMOUS_ACCOUNT_CONTEXT && current !== userId)
      ) {
        return 'superseded';
      }
      throw signOutFailedError(err);
    }
    if (response.remaining === null) {
      try {
        const boot = await bootstrapAuth({ forceRefresh: true });
        if ((boot.multi_account?.account_count ?? 0) > 0) {
          await postLogoutAllAccounts();
        }
      } catch {
        // This tab is signed out already; the other accounts stay listed until the next attempt.
      }
    }
    finishConfirmedSignOut(userId);
    clearAllRegistrationDrafts();
    accountsKeyRef.current = null;
    accountsSeqRef.current += 1;
    setAccounts(null);
    setMultiAccount((prev) => (prev ? { enabled: prev.enabled } : prev));
    postAuthBroadcast({ type: 'accounts_changed' });
    return 'signed_out';
  }, [finishConfirmedSignOut, postAuthBroadcast]);

  /** Remove one account from this browser (Manage accounts). */
  const removeAccount = useCallback(
    async (member: AccountMemberView): Promise<{ signedOut: boolean; remaining: number } | null> => {
      const accountId = member.id;
      if (!accountId) return null;
      if (!(await beforeAccountOperation({ operation: 'remove', accountId, activeAccount: member.active }))) {
        return null;
      }
      const response = await postRemoveAccount(accountId);
      if (response.signed_out) {
        // The active account was removed: this tab is signed out of it.
        finishConfirmedSignOut(userRef.current?.id ?? null);
        await refreshChooserState();
      } else {
        clearRegistrationDraftsForUser(member.user.id);
        setMultiAccount((prev) =>
          prev && prev.account_count !== undefined ? { ...prev, account_count: response.remaining } : prev,
        );
        accountsKeyRef.current = null;
        void refreshAccounts().catch(() => undefined);
      }
      postAuthBroadcast({ type: 'accounts_changed' });
      return { signedOut: response.signed_out, remaining: response.remaining };
    },
    [finishConfirmedSignOut, postAuthBroadcast, refreshAccounts, refreshChooserState],
  );

  /**
   * "Start a new account list on this browser" (Regroup, ADR 3.5.3). A 409
   * `account_group_in_sync` means the list was fine after all; either way the list reloads.
   */
  const regroupAccounts = useCallback(async (): Promise<void> => {
    try {
      await postRegroupAccounts();
    } catch (err) {
      if (!(err instanceof ApiError && err.code === 'account_group_in_sync')) throw err;
    }
    accountsKeyRef.current = null;
    await refreshUser({ forceRefresh: true });
    await refreshAccounts().catch(() => undefined);
    postAuthBroadcast({ type: 'accounts_changed' });
  }, [postAuthBroadcast, refreshAccounts, refreshUser]);

  /**
   * A14: a fresh bootstrap right before add-mode credentials go out. Refuses when the API has no
   * `multi_account` block or it is off, and when the browser changed account meanwhile.
   */
  const checkAddAccountAvailable = useCallback(async (): Promise<AddAccountAvailability> => {
    const expected = getBlockingAccountContext() ?? getCurrentAccountContext();
    let boot: BootstrapAuthResult;
    try {
      boot = await bootstrapAuth({ forceRefresh: true });
    } catch {
      return 'unreachable';
    }
    const identity = boot.authenticated && boot.user ? boot.user.id : ANONYMOUS_ACCOUNT_CONTEXT;
    if (expected !== null && identity !== expected) {
      void requestTransition('account_context_mismatch');
      return 'identity_changed';
    }
    setMultiAccount(boot.multi_account ?? null);
    noteBootstrapAccountGroupState(boot.multi_account);
    return isMultiAccountEnabled(boot.multi_account) && !accountsUnsupportedRef.current
      ? 'available'
      : 'disabled';
  }, []);

  // While another tab's switch pauses this one, the list tells whether "Switch back" is possible.
  const pausedForSwitchBack = Boolean(
    transitionBlock && transitionBlock.kind === 'paused' && !transitionBlock.reloading,
  );
  const multiAccountEnabled = isMultiAccountEnabled(multiAccount) && !accountsUnsupported;
  useEffect(() => {
    if (!pausedForSwitchBack || !multiAccountEnabled) return undefined;
    let active = true;
    Promise.resolve().then(() => {
      if (active) void refreshAccounts({ overlay: true }).catch(() => undefined);
    });
    return () => {
      active = false;
    };
  }, [multiAccountEnabled, pausedForSwitchBack, refreshAccounts]);

  const clearSuspendedFlag = useCallback(() => {
    setSuspendedReason(null);
  }, []);

  const clearDeactivatedFlag = useCallback(() => {
    setDeactivatedReason(null);
  }, []);

  const accountChooserState =
    !user && multiAccountEnabled && (multiAccount?.account_count ?? 0) > 0;
  const switchingAccountId = switchProgress?.accountId ?? null;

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
      multiAccountEnabled,
      accountChooserState,
      accounts,
      accountsOutOfSync,
      switchingAccountId,
      refreshAccounts,
      switchAccount,
      requestAccountVerification,
      removeAccount,
      logoutAllAccounts,
      signOutCurrent,
      regroupAccounts,
      checkAddAccountAvailable,
      finishPasskeyAccountEntry,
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
      multiAccountEnabled,
      accountChooserState,
      accounts,
      accountsOutOfSync,
      switchingAccountId,
      refreshAccounts,
      switchAccount,
      requestAccountVerification,
      removeAccount,
      logoutAllAccounts,
      signOutCurrent,
      regroupAccounts,
      checkAddAccountAvailable,
      finishPasskeyAccountEntry,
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

  // "Switch back to <A>" while another tab's switch pauses this one (ADR 3.9.3, MA-T3-17).
  const switchBackMember =
    pausedForSwitchBack && transitionBlock?.returnToUserId && accounts
      ? (accounts.accounts.find(
          (account) =>
            account.id !== null &&
            !account.active &&
            account.state !== 'unavailable' &&
            account.user.id === transitionBlock.returnToUserId,
        ) ?? null)
      : null;
  const switchBackAction = switchBackMember ? (
    <Button
      type="button"
      variant="secondary"
      loading={switchingAccountId === switchBackMember.id}
      disabled={switchingAccountId !== null}
      onClick={() => {
        if (switchBackMember.state === 'ready') {
          void switchAccount(switchBackMember, { fromOverlay: true });
        } else {
          requestAccountVerification(switchBackMember, { fromOverlay: true });
        }
      }}
    >
      {`Switch back to ${switchBackMember.user.name}`}
    </Button>
  ) : undefined;

  return (
    <AuthContext.Provider value={value}>
      {/* A tab about to reload as another account keeps none of the previous account's page. */}
      {transitionBlock?.reloading ? null : children}
      {transitionBlock ? (
        <AccountTransitionOverlay
          variant={transitionBlock.kind}
          accountName={transitionBlock.name}
          reloading={transitionBlock.reloading}
          secondaryAction={switchBackAction}
        />
      ) : switchProgress ? (
        <AccountTransitionOverlay
          variant="switching"
          accountName={switchProgress.name}
          status={
            switchProgress.phase === 'finishing'
              ? 'Finishing your last change…'
              : `Switching to ${switchProgress.name}…`
          }
        />
      ) : null}
      {confirmRequest ? (
        <ConfirmDialog
          open
          destructive
          title={confirmRequest.title}
          description={confirmRequest.description}
          confirmLabel={confirmRequest.confirmLabel}
          cancelLabel={confirmRequest.cancelLabel}
          onConfirm={() => settleConfirm(true)}
          onCancel={() => settleConfirm(false)}
        />
      ) : null}
      {verifyRequest ? (
        <Suspense fallback={null}>
          <VerifyAccountDialog
            key={verifyRequest.member.id ?? verifyRequest.member.user.id}
            request={verifyRequest}
            onClose={() => setVerifyRequest(null)}
          />
        </Suspense>
      ) : null}
      <OfflineCheckInGuardHost />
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
