/**
 * Session lifetimes of roster owners (ADR-multi-account 3.10.4), kept apart from the offline
 * check-in store so every page can record them without loading the store.
 *
 * `rosterValidUntil` is the owner's session expiry minus 60 s on the server-adjusted clock, from
 * the `expires_in` of the last bootstrap, sign-in, switch or renew answer. The store reads it when
 * it saves a roster and moves the owner's persisted deadline with it.
 */
import {
  ANONYMOUS_ACCOUNT_CONTEXT,
  getCurrentAccountContext,
  isAccountContextBlocked,
  isValidAccountContextValue,
} from './accountContext';
import { offlineNow } from './offlineClock';

export const ROSTER_SESSION_MARGIN_MS = 60_000;

const rosterDeadlines = new Map<string, number>();
let onDeadline: ((ownerPid: string, rosterValidUntil: number) => void) | null = null;
let confirmer: (() => Promise<void>) | null = null;

function isOwnerPid(value: unknown): value is string {
  return isValidAccountContextValue(value) && value !== ANONYMOUS_ACCOUNT_CONTEXT;
}

/** Records the owner's session lifetime (`session_expires_in` / `expires_in`, in seconds). */
export function noteOwnerSessionExpiry(ownerPid: string, expiresInSeconds: number | null | undefined): void {
  if (!isOwnerPid(ownerPid) || typeof expiresInSeconds !== 'number' || !Number.isFinite(expiresInSeconds)) {
    return;
  }
  const until = offlineNow() + expiresInSeconds * 1000 - ROSTER_SESSION_MARGIN_MS;
  rosterDeadlines.set(ownerPid, until);
  onDeadline?.(ownerPid, until);
}

/** The owner's last known `rosterValidUntil`, if any. */
export function getRosterValidUntil(ownerPid: string): number | undefined {
  return rosterDeadlines.get(ownerPid);
}

export function knownRosterDeadlines(): ReadonlyMap<string, number> {
  return rosterDeadlines;
}

/** The active account's session end as last reported (server-adjusted clock), if known. */
export function getOwnSessionEndsAt(): number | null {
  if (isAccountContextBlocked()) return null;
  const owner = getCurrentAccountContext();
  if (!isOwnerPid(owner)) return null;
  const until = rosterDeadlines.get(owner);
  return until === undefined ? null : until + ROSTER_SESSION_MARGIN_MS;
}

/** The store follows new deadlines while it is loaded. */
export function setRosterDeadlineListener(listener: ((ownerPid: string, until: number) => void) | null): void {
  onDeadline = listener;
}

/** Online, an expired local session deadline is first confirmed with a bootstrap (AuthContext). */
export function setOfflineSessionConfirmer(next: (() => Promise<void>) | null): void {
  confirmer = next;
}

export function getOfflineSessionConfirmer(): (() => Promise<void>) | null {
  return confirmer;
}

/** Test helper: a new page instance. */
export function resetOfflineSessionForTests(): void {
  rosterDeadlines.clear();
  confirmer = null;
}
