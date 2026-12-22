/**
 * Server-confirmed identity of this page instance (ADR-multi-account 3.9.1).
 *
 * The state changes only from server answers (bootstrap, a completed sign-in, a confirmed
 * sign-out) and decides how the page follows a new identity:
 *
 * | New identity | Condition                            | Result                        |
 * |--------------|--------------------------------------|-------------------------------|
 * | user P       | no user rendered yet                 | remember P, update in place   |
 * | user P       | P is the first user this page showed | update in place               |
 * | user P       | P is someone else                    | block, then reload (3.9.3)    |
 * | anonymous    | any                                  | update in place, keep the pid |
 *
 * A tab that rendered A, went anonymous in place and then sees B therefore reloads, so state
 * filled while A was rendered never reaches B's UI. The module holds no personal data besides
 * the pids, and nothing here is persisted.
 */

export const ANONYMOUS_ACCOUNT_CONTEXT = 'anonymous';

export type AccountTransitionMode = 'in_place' | 'reload';

export interface AccountContextSnapshot {
  /** `null` until the first bootstrap, then `anonymous` or the user pid this tab renders. */
  readonly current: string | null;
  /** The first user pid this page instance rendered. Set once, never cleared. */
  readonly firstRenderedUserPid: string | null;
  /** `blocked` while the browser holds an identity this page must not render in place. */
  readonly mode: 'normal' | 'blocked';
  /** The server identity that caused the block (`mode === 'blocked'` only). */
  readonly blockedBy: string | null;
}

const INITIAL_SNAPSHOT: AccountContextSnapshot = Object.freeze({
  current: null,
  firstRenderedUserPid: null,
  mode: 'normal',
  blockedBy: null,
});

const CANONICAL_UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;

let snapshot: AccountContextSnapshot = INITIAL_SNAPSHOT;
const listeners = new Set<() => void>();

let identityExpected = false;
let identitySettled = false;
let settleWaiters: Array<() => void> = [];

/** Same rule as the server: exactly `anonymous` or a canonical lowercase hyphenated UUID. */
export function isValidAccountContextValue(value: unknown): value is string {
  return (
    value === ANONYMOUS_ACCOUNT_CONTEXT || (typeof value === 'string' && CANONICAL_UUID.test(value))
  );
}

function update(next: Partial<AccountContextSnapshot>): void {
  const merged: AccountContextSnapshot = { ...snapshot, ...next };
  if (
    merged.current === snapshot.current &&
    merged.firstRenderedUserPid === snapshot.firstRenderedUserPid &&
    merged.mode === snapshot.mode &&
    merged.blockedBy === snapshot.blockedBy
  ) {
    return;
  }
  snapshot = Object.freeze(merged);
  for (const listener of Array.from(listeners)) {
    listener();
  }
}

function settleIdentity(): void {
  identitySettled = true;
  const waiters = settleWaiters;
  settleWaiters = [];
  for (const resolve of waiters) resolve();
}

/** Stable until the state changes (usable with `useSyncExternalStore`). */
export function getAccountContextSnapshot(): AccountContextSnapshot {
  return snapshot;
}

export function subscribeAccountContext(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function getCurrentAccountContext(): string | null {
  return snapshot.current;
}

export function getFirstRenderedUserPid(): string | null {
  return snapshot.firstRenderedUserPid;
}

export function isAccountContextBlocked(): boolean {
  return snapshot.mode === 'blocked';
}

export function getBlockingAccountContext(): string | null {
  return snapshot.blockedBy;
}

/**
 * Applies a server-confirmed identity (`anonymous` or a user pid) with the table above. On
 * `reload` the page is blocked at once, before the caller renders anything.
 */
export function applyBootstrapIdentity(identity: string): AccountTransitionMode {
  let mode: AccountTransitionMode;
  if (identity === ANONYMOUS_ACCOUNT_CONTEXT) {
    update({ current: ANONYMOUS_ACCOUNT_CONTEXT, mode: 'normal', blockedBy: null });
    mode = 'in_place';
  } else if (
    snapshot.firstRenderedUserPid === null ||
    snapshot.firstRenderedUserPid === identity
  ) {
    update({ current: identity, firstRenderedUserPid: identity, mode: 'normal', blockedBy: null });
    mode = 'in_place';
  } else {
    update({ mode: 'blocked', blockedBy: identity });
    mode = 'reload';
  }
  settleIdentity();
  return mode;
}

/**
 * Called by `AuthProvider` before its first bootstrap: from now on mutations wait for that
 * bootstrap and GETs sent before it are checked against it. Pages without the provider (unit
 * tests, isolated widgets) keep today's header-less behavior.
 */
export function expectAccountIdentity(): void {
  identityExpected = true;
}

/**
 * A page lifecycle starts when its `AuthProvider` mounts (the app mounts one, at the router root):
 * no user rendered yet, and requests are bound to the identity its first bootstrap reports.
 */
export function beginAccountIdentityLifecycle(): void {
  snapshot = INITIAL_SNAPSHOT;
  identitySettled = false;
  identityExpected = true;
  for (const listener of Array.from(listeners)) {
    listener();
  }
}

export function isAccountIdentityExpected(): boolean {
  return identityExpected;
}

export function isAccountIdentitySettled(): boolean {
  return identitySettled;
}

/** Resolves once the first identity is known, or once the first bootstrap failed. */
export function whenAccountIdentitySettled(): Promise<void> {
  if (identitySettled || !identityExpected) return Promise.resolve();
  return new Promise<void>((resolve) => {
    settleWaiters.push(resolve);
  });
}

/** The first bootstrap failed: release waiting requests into today's session-error state. */
export function releaseAccountIdentityWaiters(): void {
  settleIdentity();
}

/** Path, query and fragment of the current document, for a same-path reload. */
export function currentDocumentPath(): string {
  const { pathname, search, hash } = window.location;
  return `${pathname}${search}${hash}`;
}

/** Hard navigation (a new page instance). Kept here so tests can observe it. */
export function hardNavigate(url: string): void {
  window.location.replace(url);
}

/** Test helper: a fresh page instance. */
export function resetAccountContextForTests(): void {
  snapshot = INITIAL_SNAPSHOT;
  identityExpected = false;
  settleIdentity();
  identitySettled = false;
  for (const listener of Array.from(listeners)) {
    listener();
  }
}
