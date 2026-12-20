/**
 * Sync and discard of the active owner's pending offline check-ins (ADR-multi-account 3.10.5,
 * revision 4 A1 and A6).
 *
 * - Only the active owner's own records are sent, as that owner (`X-Account-Context` = owner,
 *   checked again right before each request), in batches of at most 500 in scan order. Results
 *   map to entries by position and only answered entries leave the device.
 * - Errors are keyed on `errors.code` (A1): 401 and 409 `account_context_mismatch` stop and leave
 *   the transition handler to decide; 409 `check_in_window_closed` ends that event's retention;
 *   409 `check_in_unavailable` keeps the records; 403 and 404 purge the roster and keep the
 *   records; 429, 5xx and network errors keep everything and retry with backoff; any other
 *   status keeps the records, reports the error and does not retry by itself.
 * - One Web Lock `fcaj-offline-sync:${ownerPid}:${eventId}` per owner and event (where the browser
 *   has Web Locks) plus an in-tab queue, so two tabs never send the same records at once and a
 *   discard never races a sync.
 * - Logs carry counts only, never ticket codes (MA-T11-11).
 */
import { ApiError, apiFetch, discardOfflineCheckIns, syncEventCheckIns } from './api';
import { getFriendlyErrorMessage } from './errors';
import { computeBackoffDelayMs } from './httpRetry';
import {
  applySyncResults,
  countOwnPending,
  deleteOfflinePack,
  discardOwnPending,
  endRetentionForEvent,
  getOfflineOwner,
  getOwnPendingSummary,
  listOwnPending,
  listOwnPendingEntryIds,
  listQuarantineEventsAwaitingDeadline,
  setQuarantineEventDeadline,
} from './offlineCheckInStore';
import { isAccountContextBlockedError } from './requestIdentity';
import type { SyncCheckInsResponse } from '../types/api';

export const MAX_OFFLINE_SYNC_BATCH = 500;
/** `POST /api/v1/me/offline-check-ins/discards` accepts `count` 1..=10000. */
const MAX_DISCARD_COUNT = 10_000;
const MAX_ROUNDS_PER_RUN = 40;
const RETRY_INITIAL_MS = 2_000;
const RETRY_MAX_MS = 5 * 60_000;

export type OfflineSyncErrorKind =
  | 'offline'
  | 'transition'
  | 'window_closed'
  | 'unavailable'
  | 'access_lost'
  | 'transient'
  | 'failed';

export interface OfflineSyncError {
  kind: OfflineSyncErrorKind;
  code: string | null;
  message: string;
  /** The error the request failed with, when there was one. */
  cause?: unknown;
}

export interface OfflineSyncEventResult {
  eventId: string;
  /** Entries sent in this run. */
  sent: number;
  /** Entries the server answered (they left the device). */
  answered: number;
  /** All answers of this run, merged. */
  report: SyncCheckInsResponse | null;
  error: OfflineSyncError | null;
  /** The owner's pending check-ins of this event after the run. */
  remaining: number;
}

export interface OfflineSyncRunResult {
  ownerPid: string | null;
  events: OfflineSyncEventResult[];
}

// ---------------------------------------------------------------------------------------------
// Partition lock: one sync or discard per owner and event
// ---------------------------------------------------------------------------------------------

const partitionQueues = new Map<string, Promise<unknown>>();

function withPartitionLock<T>(ownerPid: string, eventId: string, run: () => Promise<T>): Promise<T> {
  const name = `fcaj-offline-sync:${ownerPid}:${eventId}`;
  const previous = partitionQueues.get(name) ?? Promise.resolve();
  const locked = (): Promise<T> => {
    const locks = typeof navigator === 'undefined' ? undefined : navigator.locks;
    if (!locks || typeof locks.request !== 'function') return run();
    return locks.request(name, run) as Promise<T>;
  };
  const next = previous.then(locked, locked);
  const settled = next.then(
    () => undefined,
    () => undefined,
  );
  partitionQueues.set(name, settled);
  void settled.then(() => {
    if (partitionQueues.get(name) === settled) partitionQueues.delete(name);
  });
  return next;
}

// ---------------------------------------------------------------------------------------------
// Sync
// ---------------------------------------------------------------------------------------------

function isOnline(): boolean {
  return typeof navigator === 'undefined' || navigator.onLine !== false;
}

/** The A1 error table, keyed on `errors.code`. */
export function classifyOfflineSyncError(err: unknown): OfflineSyncError {
  if (isAccountContextBlockedError(err)) {
    return { kind: 'transition', code: 'account_context_mismatch', message: err.message, cause: err };
  }
  if (err instanceof ApiError) {
    const message = getFriendlyErrorMessage(err);
    const base = { code: err.code, message, cause: err };
    if (err.status === 401 || (err.status === 409 && err.code === 'account_context_mismatch')) {
      return { kind: 'transition', ...base };
    }
    if (err.status === 409 && err.code === 'check_in_window_closed') {
      return { kind: 'window_closed', ...base };
    }
    if (err.status === 409 && err.code === 'check_in_unavailable') {
      return { kind: 'unavailable', ...base };
    }
    if (err.status === 403 || err.status === 404) {
      return { kind: 'access_lost', ...base };
    }
    if (err.status === 429 || err.status >= 500 || err.status === 0 || err.status === 408) {
      return { kind: 'transient', ...base };
    }
    return { kind: 'failed', ...base };
  }
  return {
    kind: 'failed',
    code: null,
    message: err instanceof Error && err.message ? err.message : 'Offline check-ins could not be synced.',
    cause: err,
  };
}

function mergeReports(
  previous: SyncCheckInsResponse | null,
  next: SyncCheckInsResponse,
): SyncCheckInsResponse {
  if (!previous) return next;
  return {
    checked_in_count: previous.checked_in_count + next.checked_in_count,
    already_checked_in_count: previous.already_checked_in_count + next.already_checked_in_count,
    conflict_count: previous.conflict_count + next.conflict_count,
    results: [...previous.results, ...next.results],
    summary: next.summary,
  };
}

async function runPartitionSync(ownerPid: string, eventId: string): Promise<OfflineSyncEventResult> {
  const result: OfflineSyncEventResult = {
    eventId,
    sent: 0,
    answered: 0,
    report: null,
    error: null,
    remaining: 0,
  };
  for (let round = 0; round < MAX_ROUNDS_PER_RUN; round += 1) {
    if (getOfflineOwner() !== ownerPid) {
      result.error = {
        kind: 'transition',
        code: 'account_context_mismatch',
        message: 'This browser changed account. Sign in again to sync these check-ins.',
      };
      break;
    }
    if (!isOnline()) {
      result.error = { kind: 'offline', code: null, message: 'Sync needs a connection.' };
      break;
    }
    // Records past their local deadline stay hidden from sync (A3).
    const batch = (await listOwnPending(eventId)).slice(0, MAX_OFFLINE_SYNC_BATCH);
    if (batch.length === 0) break;
    let report: SyncCheckInsResponse;
    try {
      report = await syncEventCheckIns(
        eventId,
        {
          entries: batch.map((record) => ({
            ticket_id: record.ticketId,
            method: record.method,
            scanned_at: record.scannedAt,
          })),
        },
        { accountContext: ownerPid },
      );
    } catch (err) {
      result.error = classifyOfflineSyncError(err);
      break;
    }
    result.sent += batch.length;
    const answered = Math.min(batch.length, report.results.length);
    result.answered += answered;
    result.report = mergeReports(result.report, report);
    await applySyncResults(
      eventId,
      batch.map((record) => record.entryId),
      report,
    );
    // Unanswered entries would be sent again unchanged: stop for now.
    if (answered < batch.length) break;
  }

  switch (result.error?.kind) {
    case 'window_closed': {
      // Only this endpoint's answer ends retention (A1); the pack download's only purges the roster.
      const ended = await endRetentionForEvent(eventId);
      console.info(`Offline check-in sync: the sync window closed; ${ended} check-ins left this device.`);
      break;
    }
    case 'access_lost':
      // No check-in access to this event any more: the roster goes, the records stay (R4, R10).
      await deleteOfflinePack(eventId);
      break;
    default:
      break;
  }
  result.remaining = await countOwnPending(eventId);
  return result;
}

const inFlight = new Map<string, Promise<OfflineSyncEventResult>>();

function syncPartition(ownerPid: string, eventId: string): Promise<OfflineSyncEventResult> {
  const name = `${ownerPid}:${eventId}`;
  const running = inFlight.get(name);
  if (running) return running;
  const run = withPartitionLock(ownerPid, eventId, () => runPartitionSync(ownerPid, eventId)).finally(() => {
    if (inFlight.get(name) === run) inFlight.delete(name);
  });
  inFlight.set(name, run);
  return run;
}

let retryTimer: ReturnType<typeof setTimeout> | null = null;
let retryAttempt = 0;

function scheduleRetry(): void {
  if (retryTimer !== null) return;
  retryAttempt += 1;
  const delay = Math.min(computeBackoffDelayMs(retryAttempt, RETRY_INITIAL_MS, 2, 500), RETRY_MAX_MS);
  retryTimer = setTimeout(() => {
    retryTimer = null;
    void syncOwnPendingCheckIns();
  }, delay);
}

/**
 * Syncs the active owner's pending check-ins (one event, or every event with records). Records
 * of other accounts are never read, counted or sent (R2).
 */
export async function syncOwnPendingCheckIns(options?: { eventId?: string }): Promise<OfflineSyncRunResult> {
  const ownerPid = getOfflineOwner();
  if (!ownerPid) return { ownerPid: null, events: [] };
  const summary = await getOwnPendingSummary(options?.eventId);
  const eventIds = summary.events.map((event) => event.eventId);
  const events: OfflineSyncEventResult[] = [];
  for (const eventId of eventIds) {
    const result = await syncPartition(ownerPid, eventId);
    events.push(result);
    // The browser left this account: nothing else is sent for it.
    if (result.error?.kind === 'transition') break;
  }
  if (events.some((event) => event.error?.kind === 'transient')) {
    scheduleRetry();
  } else if (events.length > 0 && events.every((event) => event.error === null)) {
    retryAttempt = 0;
  }
  return { ownerPid, events };
}

/** Sync triggers of ADR 3.10.5: the `online` event (bootstraps and pages call the sync directly). */
export function startOfflineSyncTriggers(): () => void {
  if (typeof window === 'undefined') return () => undefined;
  const onOnline = () => {
    void syncOwnPendingCheckIns().catch(() => undefined);
  };
  window.addEventListener('online', onOnline);
  return () => window.removeEventListener('online', onOnline);
}

// ---------------------------------------------------------------------------------------------
// Discard (R7, A6)
// ---------------------------------------------------------------------------------------------

export type OfflineDiscardOutcome =
  | { kind: 'discarded'; count: number }
  | { kind: 'count_changed'; count: number }
  | { kind: 'nothing' }
  | { kind: 'offline' }
  | { kind: 'failed'; message: string };

/**
 * Discards the active owner's pending check-ins of one event after the audit call answered 204.
 * The partition lock is held from reading the count until the local deletion (A6); when the
 * count is no longer `expectedCount` nothing is sent and the caller asks again. Any failure
 * deletes nothing.
 */
export async function discardOwnPendingCheckIns(
  eventId: string,
  expectedCount: number,
): Promise<OfflineDiscardOutcome> {
  const ownerPid = getOfflineOwner();
  if (!ownerPid) {
    return { kind: 'failed', message: 'Sign in again to delete these check-ins.' };
  }
  if (!isOnline()) return { kind: 'offline' };
  return withPartitionLock(ownerPid, eventId, async (): Promise<OfflineDiscardOutcome> => {
    if (getOfflineOwner() !== ownerPid) {
      return { kind: 'failed', message: 'This browser changed account. Nothing was deleted.' };
    }
    const entryIds = await listOwnPendingEntryIds(eventId);
    if (entryIds.length === 0) return { kind: 'nothing' };
    if (entryIds.length !== expectedCount) return { kind: 'count_changed', count: entryIds.length };
    let discarded = 0;
    for (let start = 0; start < entryIds.length; start += MAX_DISCARD_COUNT) {
      const chunk = entryIds.slice(start, start + MAX_DISCARD_COUNT);
      try {
        await discardOfflineCheckIns(eventId, chunk.length, { accountContext: ownerPid });
      } catch (err) {
        if (discarded > 0) {
          return {
            kind: 'failed',
            message: `${discarded} check-ins were deleted; the rest could not be. ${getFriendlyErrorMessage(err)}`,
          };
        }
        return { kind: 'failed', message: getFriendlyErrorMessage(err) };
      }
      discarded += await discardOwnPending(eventId, chunk);
    }
    return { kind: 'discarded', count: discarded };
  });
}

// ---------------------------------------------------------------------------------------------
// Quarantine deadlines (A13)
// ---------------------------------------------------------------------------------------------

const QUARANTINE_GRACE_MS = 24 * 60 * 60 * 1000;

/**
 * Online, fetches the public event of the active owner's quarantined records: their deadline is
 * the earlier of their plaintext `syncClosesAt` and `ends_at` + 24 h; a 404 ends their retention.
 */
export async function refreshQuarantineDeadlines(): Promise<void> {
  if (!isOnline()) return;
  const eventIds = await listQuarantineEventsAwaitingDeadline();
  for (const eventId of eventIds) {
    try {
      const event = await apiFetch<{ ends_at?: string | null }>(
        `/api/v1/events/${encodeURIComponent(eventId)}`,
        { retryOnTransient: false },
      );
      const endsAt = Date.parse(event?.ends_at ?? '');
      if (Number.isFinite(endsAt)) {
        await setQuarantineEventDeadline(eventId, new Date(endsAt + QUARANTINE_GRACE_MS).toISOString());
      }
    } catch (err) {
      if (err instanceof ApiError && err.status === 404) {
        await setQuarantineEventDeadline(eventId, 'gone');
      }
    }
  }
}

/** Test helper: forget scheduled retries and in-flight runs. */
export function resetOfflineSyncForTests(): void {
  if (retryTimer !== null) clearTimeout(retryTimer);
  retryTimer = null;
  retryAttempt = 0;
  inFlight.clear();
  partitionQueues.clear();
}
