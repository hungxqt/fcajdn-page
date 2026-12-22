/**
 * Binds every API request of this tab to the identity it renders (ADR-multi-account 3.9.2).
 *
 * - `withAccountContext` adds `X-Account-Context` once the identity is known. Before the first
 *   bootstrap GETs go out without it (and never wait); mutations wait for that bootstrap.
 * - `confirmPreBootstrapResponse` compares the server's `X-Account-Resolved` echo of such a GET
 *   with the bootstrap result and asks for one re-send when they differ.
 * - `mayRetryAfterCsrfInvalid` allows the single CSRF retry only when the identity did not change.
 * - `reportAccountContextMismatch` turns a 409 `account_context_mismatch` or a session 401 into
 *   a transition request. A mutation is never re-sent across an identity change.
 * - The transition handler (registered by `AuthContext`) is single-flight.
 *
 * Identity discovery (`csrf.ts`: bootstrap, csrf and the legacy fallback) sends no header and
 * never waits, so it cannot deadlock on itself.
 */
import {
  ANONYMOUS_ACCOUNT_CONTEXT,
  getBlockingAccountContext,
  getCurrentAccountContext,
  isAccountContextBlocked,
  isAccountIdentityExpected,
  isAccountIdentitySettled,
  isValidAccountContextValue,
  whenAccountIdentitySettled,
} from './accountContext';
import { bootstrapAuth, clearCsrfToken, ensureCsrfToken, type BootstrapAuthResult } from './csrf';

export const ACCOUNT_CONTEXT_HEADER = 'X-Account-Context';
export const ACCOUNT_RESOLVED_HEADER = 'X-Account-Resolved';

/** Thrown locally, without touching the network, while this tab is blocked by a transition. */
export class AccountContextBlockedError extends Error {
  constructor() {
    super('This tab is paused because this browser switched to another account. Reload the page to continue.');
    this.name = 'AccountContextBlockedError';
  }
}

export function isAccountContextBlockedError(err: unknown): err is AccountContextBlockedError {
  return err instanceof AccountContextBlockedError;
}

export interface AccountContextRequest {
  /** The caller's headers plus `X-Account-Context` when the identity is known. */
  headers: Record<string, string>;
  /** The identity this request was sent for (`null` before the first bootstrap). */
  sentContext: string | null;
  /** Sent before the first bootstrap: the response must pass `confirmPreBootstrapResponse`. */
  preBootstrap: boolean;
}

export function isReadMethod(method: string): boolean {
  const upper = method.toUpperCase();
  return upper === 'GET' || upper === 'HEAD';
}

function withIdentity(
  headers: Record<string, string>,
  identity: string | null,
  preBootstrap: boolean,
): AccountContextRequest {
  const out: Record<string, string> = { ...headers };
  if (identity !== null && isValidAccountContextValue(identity)) {
    out[ACCOUNT_CONTEXT_HEADER] = identity;
  }
  return { headers: out, sentContext: identity, preBootstrap };
}

function resolveAccountContext(
  headers: Record<string, string>,
  overlay: boolean,
  read: boolean,
): AccountContextRequest {
  if (isAccountContextBlocked()) {
    if (!overlay) throw new AccountContextBlockedError();
    return withIdentity(headers, getBlockingAccountContext(), false);
  }
  const current = getCurrentAccountContext();
  if (current === null) {
    return withIdentity(headers, null, read && isAccountIdentityExpected());
  }
  return withIdentity(headers, current, false);
}

/**
 * Adds the tab's identity to a request. Returns synchronously unless a mutation has to wait for
 * the first bootstrap. Throws `AccountContextBlockedError` while blocked, unless the request
 * comes from the transition overlay (`overlay`), which speaks for the server identity.
 */
export function withAccountContext(
  headers: Record<string, string>,
  options: { method: string; overlay?: boolean },
): AccountContextRequest | Promise<AccountContextRequest> {
  const read = isReadMethod(options.method);
  const overlay = options.overlay === true;
  const mustWait =
    !read &&
    getCurrentAccountContext() === null &&
    isAccountIdentityExpected() &&
    !isAccountIdentitySettled() &&
    !isAccountContextBlocked();
  if (!mustWait) return resolveAccountContext(headers, overlay, read);
  return whenAccountIdentitySettled().then(() => resolveAccountContext(headers, overlay, read));
}

/** `withAccountContext` for GET and HEAD, which never wait. */
export function withReadAccountContext(
  headers: Record<string, string>,
  options?: { overlay?: boolean },
): AccountContextRequest {
  return resolveAccountContext(headers, options?.overlay === true, true);
}

/**
 * For a GET sent before the first bootstrap: waits for that bootstrap and compares a valid
 * `X-Account-Resolved` with it. `retry` means the response belongs to another identity and must
 * be discarded; the GET may be sent once more (now with the header). A missing or malformed echo
 * (an API without the echo) and a failed first bootstrap both accept the response.
 */
export async function confirmPreBootstrapResponse(
  response: { headers: { get(name: string): string | null } },
  request: AccountContextRequest,
): Promise<'accept' | 'retry'> {
  if (!request.preBootstrap) return 'accept';
  const echo = response.headers.get(ACCOUNT_RESOLVED_HEADER);
  // No usable echo (an API without it): accept at once, as an older API would be.
  if (!isValidAccountContextValue(echo)) return 'accept';
  await whenAccountIdentitySettled();
  const current = getCurrentAccountContext();
  if (current === null) return 'accept';
  return echo === current ? 'accept' : 'retry';
}

let csrfIdentityProbe: Promise<BootstrapAuthResult> | null = null;

function probeServerIdentity(): Promise<BootstrapAuthResult> {
  if (!csrfIdentityProbe) {
    clearCsrfToken();
    const probe = bootstrapAuth({ forceRefresh: true }).finally(() => {
      if (csrfIdentityProbe === probe) csrfIdentityProbe = null;
    });
    csrfIdentityProbe = probe;
  }
  return csrfIdentityProbe;
}

/**
 * After a 403 `csrf_invalid`: refreshes the token and returns true only when the request may be
 * sent again for the same identity (a fresh token is then cached). With a tracked identity this
 * is a single-flight forced bootstrap; when it shows another identity the transition starts and
 * the answer is false. Pages that track no identity refresh the token as before.
 */
export async function mayRetryAfterCsrfInvalid(sentContext: string | null): Promise<boolean> {
  if (!isAccountIdentityExpected()) {
    clearCsrfToken();
    try {
      await ensureCsrfToken(true);
      return true;
    } catch {
      return false;
    }
  }
  let boot: BootstrapAuthResult;
  try {
    boot = await probeServerIdentity();
  } catch {
    return false;
  }
  const identity = boot.authenticated && boot.user ? boot.user.id : ANONYMOUS_ACCOUNT_CONTEXT;
  if (sentContext !== null && identity === sentContext) return true;
  void requestTransition('csrf_identity_changed');
  return false;
}

const CREDENTIAL_ERROR_CODES = new Set([
  'invalid_credentials',
  'invalid_mfa_code',
  'step_up_invalid',
  'webauthn_challenge_invalid',
  'invalid_webauthn_response',
  'oauth_token_invalid',
  'oauth_state_invalid',
]);

/** 401 codes that reject a credential or challenge, not the session. */
export function isCredentialErrorCode(code: string | null | undefined): boolean {
  return typeof code === 'string' && CREDENTIAL_ERROR_CODES.has(code);
}

export function isAccountContextMismatch(status: number, code: string | null | undefined): boolean {
  return status === 409 && code === 'account_context_mismatch';
}

interface ErrorBodyLike {
  error?: string | null;
  errors?: Record<string, unknown> | null;
}

/**
 * True for a 409 `account_context_mismatch` and for a 401 other than a credential error; starts
 * the transition. The caller then throws: a mutation is never re-sent, and a GET answered
 * `signed_in` or `signed_out` may be sent once more (`shouldResendGetAfterMismatch`).
 */
export function reportAccountContextMismatch(status: number, body: ErrorBodyLike | null): boolean {
  const code = body?.error ?? null;
  if (isAccountContextMismatch(status, code)) {
    void requestTransition('account_context_mismatch');
    return true;
  }
  if (status === 401 && !isCredentialErrorCode(code)) {
    void requestTransition('unauthorized');
    return true;
  }
  return false;
}

/**
 * For a GET answered 409 `{signed_in}` or `{signed_out}`: waits for the transition and allows
 * one re-send when the page followed the new identity in place.
 */
export async function shouldResendGetAfterMismatch(
  body: ErrorBodyLike | null,
  sentContext: string | null,
): Promise<boolean> {
  const reason = body?.errors?.reason;
  if (reason !== 'signed_in' && reason !== 'signed_out') return false;
  const outcome = await (getPendingTransition() ?? requestTransition('account_context_mismatch'));
  if (outcome !== 'in_place' || isAccountContextBlocked()) return false;
  const current = getCurrentAccountContext();
  return current !== null && current !== sentContext;
}

// In-flight request registry: GETs are aborted when the tab blocks; mutations finish as sent.

interface InFlightRead {
  controller: AbortController;
  markAborted: () => void;
}

const inFlightReads = new Set<InFlightRead>();
let inFlightMutations = 0;
let mutationWaiters: Array<() => void> = [];

export interface TrackedRequest {
  /** Pass to `fetch`; follows the caller's signal. */
  readonly signal: AbortSignal;
  /** True when `abortInFlightGets` aborted this request. */
  readonly abortedForTransition: boolean;
  release(): void;
}

function flushMutationWaiters(): void {
  const waiters = mutationWaiters;
  mutationWaiters = [];
  for (const resolve of waiters) resolve();
}

export function trackRequest(method: string, parentSignal?: AbortSignal | null): TrackedRequest {
  const controller = new AbortController();
  let abortedForTransition = false;
  const onParentAbort = () => controller.abort();
  if (parentSignal) {
    if (parentSignal.aborted) controller.abort();
    else parentSignal.addEventListener('abort', onParentAbort, { once: true });
  }
  const read = isReadMethod(method);
  const entry: InFlightRead = {
    controller,
    markAborted: () => {
      abortedForTransition = true;
    },
  };
  if (read) inFlightReads.add(entry);
  else inFlightMutations += 1;
  let released = false;
  return {
    signal: controller.signal,
    get abortedForTransition() {
      return abortedForTransition;
    },
    release() {
      if (released) return;
      released = true;
      parentSignal?.removeEventListener('abort', onParentAbort);
      if (read) {
        inFlightReads.delete(entry);
      } else {
        inFlightMutations = Math.max(0, inFlightMutations - 1);
        if (inFlightMutations === 0) flushMutationWaiters();
      }
    },
  };
}

/** Aborts every in-flight GET of this tab (they were sent for the identity it leaves). */
export function abortInFlightGets(): void {
  const reads = Array.from(inFlightReads);
  inFlightReads.clear();
  for (const entry of reads) {
    entry.markAborted();
    entry.controller.abort();
  }
}

/** Resolves true once this tab's in-flight mutations finished, false after `timeoutMs`. */
export function waitForInFlightMutations(timeoutMs: number): Promise<boolean> {
  if (inFlightMutations === 0) return Promise.resolve(true);
  return new Promise<boolean>((resolve) => {
    const onDone = () => {
      clearTimeout(timer);
      resolve(true);
    };
    const timer = setTimeout(() => {
      mutationWaiters = mutationWaiters.filter((waiter) => waiter !== onDone);
      resolve(false);
    }, timeoutMs);
    mutationWaiters.push(onDone);
  });
}

// Single-flight transition handler (ADR 3.9.3), registered by AuthContext.

export type AccountTransitionReason =
  | 'account_context_mismatch'
  | 'unauthorized'
  | 'csrf_identity_changed'
  | 'broadcast'
  | 'focus'
  | 'sign_out_refused';

export type AccountTransitionOutcome = 'in_place' | 'reload' | 'failed' | 'unhandled';

type TransitionHandler = (reason: AccountTransitionReason) => Promise<AccountTransitionOutcome>;

let transitionHandler: TransitionHandler | null = null;
let runningTransition: Promise<AccountTransitionOutcome> | null = null;

export function setTransitionHandler(handler: TransitionHandler | null): void {
  transitionHandler = handler;
}

/** Starts the transition handler, or joins the run already in flight. */
export function requestTransition(reason: AccountTransitionReason): Promise<AccountTransitionOutcome> {
  if (runningTransition) return runningTransition;
  const handler = transitionHandler;
  if (!handler) return Promise.resolve('unhandled');
  const run = (async (): Promise<AccountTransitionOutcome> => {
    try {
      return await handler(reason);
    } catch {
      return 'failed';
    }
  })();
  runningTransition = run;
  void run.then(() => {
    if (runningTransition === run) runningTransition = null;
  });
  return run;
}

export function getPendingTransition(): Promise<AccountTransitionOutcome> | null {
  return runningTransition;
}

// Session-end handlers (D12): run before a signed-out state is applied.

export type SessionEndReason = 'signed_out' | 'session_ended' | 'suspended' | 'deactivated';

export interface SessionEndInfo {
  reason: SessionEndReason;
  /** The user whose session ended, when this tab knew it. */
  userId: string | null;
}

type SessionEndHandler = (info: SessionEndInfo) => void | Promise<void>;

const sessionEndHandlers = new Set<SessionEndHandler>();

export function registerSessionEndHandler(handler: SessionEndHandler): () => void {
  sessionEndHandlers.add(handler);
  return () => {
    sessionEndHandlers.delete(handler);
  };
}

/** Starts every registered handler; failures are swallowed (best-effort local cleanup). */
export function runSessionEndHandlers(info: SessionEndInfo): Promise<void> {
  return Promise.all(
    Array.from(sessionEndHandlers, async (handler) => {
      try {
        await handler(info);
      } catch {
        // Best-effort local cleanup.
      }
    }),
  ).then(() => undefined);
}

// Guards before account operations (ADR 3.10.5, 3.10.6): the offline check-in guard and the legacy
// move register here. Sign-in, switch, add, re-auth, remove and every sign-out await them before
// they send anything.

export type AccountOperation =
  | 'sign_in'
  | 'switch'
  | 'add'
  | 'reauth'
  | 'remove'
  | 'sign_out'
  | 'sign_out_all_accounts'
  | 'sign_out_all_devices';

export interface AccountOperationInfo {
  operation: AccountOperation;
  /** The member the operation targets, when it has one. */
  accountId?: string | null;
  /** Remove: the member is the active account, so this tab signs out. */
  activeAccount?: boolean;
}

/** Resolves `false` to cancel the operation (nothing is sent). */
type BeforeAccountOperationHandler = (info: AccountOperationInfo) => boolean | Promise<boolean>;

const beforeAccountOperationHandlers = new Set<BeforeAccountOperationHandler>();

export function registerBeforeAccountOperation(handler: BeforeAccountOperationHandler): () => void {
  beforeAccountOperationHandlers.add(handler);
  return () => {
    beforeAccountOperationHandlers.delete(handler);
  };
}

/** Runs the handlers in registration order; the first `false` cancels the operation. */
export async function beforeAccountOperation(info: AccountOperationInfo): Promise<boolean> {
  for (const handler of Array.from(beforeAccountOperationHandlers)) {
    if (!(await handler(info))) return false;
  }
  return true;
}

/** Test helper: forget in-flight requests and transitions (a fresh page instance). */
export function resetRequestIdentityForTests(): void {
  inFlightReads.clear();
  inFlightMutations = 0;
  flushMutationWaiters();
  runningTransition = null;
  csrfIdentityProbe = null;
}
