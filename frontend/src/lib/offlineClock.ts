/**
 * Server-adjusted clock of the offline check-in store (ADR-multi-account 3.10.3, revision 4 A3).
 *
 * - `offlineNow()` is the device clock plus the offset learned from the `Date` header of
 *   successful API responses. The store persists the offset and seeds it on its next open, so a
 *   page that starts offline still uses it: a device clock set back does not extend retention.
 * - `isServerConfirmed()` is true only after a server response in this page session, and only
 *   while the device clock has not jumped since (compared with the monotonic clock). Pending
 *   check-ins are deleted by deadline only while it is true: offline, a clock set forward or back
 *   deletes nothing until the next server response confirms the time.
 * - Rosters keep the local fail-closed rule and use `offlineNow()` alone.
 *
 * This module stays small and loads with every page (`apiFetch` feeds it); the store loads on
 * demand.
 */

/** A device clock change larger than this since the last server response voids the confirmation. */
const CLOCK_JUMP_TOLERANCE_MS = 60_000;

export interface OfflineClockSources {
  /** Device wall clock (ms since the epoch). */
  wall: () => number;
  /** Monotonic clock (ms), unaffected by device clock changes. */
  monotonic: () => number;
}

const DEFAULT_SOURCES: OfflineClockSources = {
  wall: () => Date.now(),
  monotonic: () => (typeof performance !== 'undefined' ? performance.now() : Date.now()),
};

let sources: OfflineClockSources = DEFAULT_SOURCES;
let offsetMs: number | null = null;
let confirmation: { wall: number; monotonic: number } | null = null;

/** Learns the server time from a `Date` response header; anything else keeps the previous offset. */
export function noteServerDate(header: string | null | undefined): void {
  if (!header) return;
  const serverMs = Date.parse(header);
  if (!Number.isFinite(serverMs)) return;
  const wall = sources.wall();
  offsetMs = serverMs - wall;
  confirmation = { wall, monotonic: sources.monotonic() };
}

/** Device clock plus the learned (or persisted) server offset. */
export function offlineNow(): number {
  return sources.wall() + (offsetMs ?? 0);
}

/** True after a server response in this page session while the device clock stayed steady. */
export function isServerConfirmed(): boolean {
  if (!confirmation) return false;
  const wallElapsed = sources.wall() - confirmation.wall;
  const monotonicElapsed = sources.monotonic() - confirmation.monotonic;
  return Math.abs(wallElapsed - monotonicElapsed) <= CLOCK_JUMP_TOLERANCE_MS;
}

/** The store seeds the offset an earlier page persisted, unless this page already learned one. */
export function adoptPersistedServerClockOffset(value: unknown): void {
  if (offsetMs === null && typeof value === 'number' && Number.isFinite(value)) offsetMs = value;
}

/** The offset to persist with offline records (`null` before any is known). */
export function currentServerClockOffset(): number | null {
  return offsetMs;
}

/** Test helper: replace the device and monotonic clocks (`null` restores them). */
export function setOfflineClockSourcesForTests(next: Partial<OfflineClockSources> | null): void {
  sources = next ? { ...DEFAULT_SOURCES, ...next } : DEFAULT_SOURCES;
}

/** Test helper: a new page session with no learned offset. */
export function resetOfflineClockForTests(): void {
  sources = DEFAULT_SOURCES;
  offsetMs = null;
  confirmation = null;
}
