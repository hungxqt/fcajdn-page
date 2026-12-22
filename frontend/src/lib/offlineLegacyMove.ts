/**
 * One-time move of v1 offline check-in data (ADR-multi-account 3.10.6).
 *
 * The v1 database `eventhub-offline-check-in` is never upgraded and its format never changes:
 * pre-update tabs and a rolled-back release keep working with it. v1 entries carry no scanner
 * identity, so each entry is attributed once, under the rule the previous version applied (it
 * synced queued entries as whoever was signed in), and never again:
 *
 * - v1 rosters: their `sync_closes_at` goes to the legacy bookkeeping, the event is remembered
 *   for an automatic v2 roster download while its check-in is open (A1), and the v1 roster goes.
 * - v1 outbox entries are decrypted with `aes-gcm-primary` and no AAD. An entry first seen while
 *   a fresh bootstrap shows signed-in user U (and attribution is not closed) becomes U's v2
 *   pending check-in; any other entry is recorded as unattributed and is never shown, synced or
 *   attributed by this bundle.
 * - v2 records are written before the v1 blob is rewritten without the moved (and expired)
 *   entries, in a second transaction that gives up when a pre-update tab appended meanwhile.
 * - An account operation that goes ahead without a successful move closes attribution.
 * - When v1 holds nothing, the v1 database and the bookkeeping are deleted.
 */
import { ApiError, apiFetch, getEventCheckInPack } from './api';
import { bootstrapAuth, type BootstrapAuthResult } from './csrf';
import { isServerConfirmed, offlineNow } from './offlineClock';
import { getOfflineOwner, queueLegacyPendingCheckIn, saveOfflinePack } from './offlineCheckInStore';
import {
  createIndexedDbBackend,
  getOfflineStoreBackend,
  type OfflineStoreBackend,
} from './offlineStoreBackend';
import type { CheckInPackResponse } from '../types/api';

export const LEGACY_OFFLINE_DB_NAME = 'eventhub-offline-check-in';
type LegacyStoreName = 'keys' | 'packs' | 'outbox';
const LEGACY_KEY_ID = 'aes-gcm-primary';
const LEGACY_META_KEY = 'legacy';
const LEGACY_DEADLINE_GRACE_MS = 24 * 60 * 60 * 1000;

interface LegacyEncryptedRecord {
  iv: Uint8Array;
  ciphertext: ArrayBuffer;
  updatedAt: string;
}

interface LegacyQueuedEntry {
  id: string;
  event_id: string;
  ticket_id: string;
  method: 'qr' | 'manual';
  scanned_at: string;
  ticket_code_hash: string;
}

type LegacyEntryState =
  | { state: 'moved'; owner: string; eventId: string; deadline: string }
  | { state: 'attributed'; owner: string; eventId: string; deadline: null }
  | { state: 'unattributed'; eventId: string; deadline: string | null };

interface LegacyBookkeeping {
  /** `sync_closes_at` of every event a v1 roster was seen for. */
  deadlines: Record<string, string>;
  /** Events whose v2 roster is downloaded automatically while check-in is open (A1). */
  rosterDownloads: Record<string, string>;
  processed: Record<string, LegacyEntryState>;
  attributionClosed: boolean;
}

export type LegacyMoveResult = 'none' | 'moved' | 'skipped' | 'failed';

let legacyBackend: OfflineStoreBackend<LegacyStoreName> | null = null;

function getLegacyBackend(): OfflineStoreBackend<LegacyStoreName> {
  // No schema: this bundle never creates or upgrades the v1 database.
  legacyBackend ??= createIndexedDbBackend<LegacyStoreName>({ name: LEGACY_OFFLINE_DB_NAME, schema: null });
  return legacyBackend;
}

/** Test helper: inject the v1 backend (`null` restores IndexedDB). */
export function setLegacyOfflineBackendForTests(backend: OfflineStoreBackend<LegacyStoreName> | null): void {
  legacyBackend = backend;
}

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null;
}

function isInstant(value: unknown): value is string {
  return typeof value === 'string' && Number.isFinite(Date.parse(value));
}

function isLegacyRecord(value: unknown): value is LegacyEncryptedRecord {
  return (
    isObject(value) &&
    ArrayBuffer.isView(value.iv) &&
    Object.prototype.toString.call(value.ciphertext) === '[object ArrayBuffer]'
  );
}

function isLegacyEntry(value: unknown): value is LegacyQueuedEntry {
  return (
    isObject(value) &&
    typeof value.id === 'string' &&
    /^[A-Za-z0-9-]{1,128}$/.test(value.id) &&
    typeof value.event_id === 'string' &&
    /^[A-Za-z0-9-]{1,64}$/.test(value.event_id) &&
    typeof value.ticket_id === 'string' &&
    value.ticket_id.length > 0 &&
    (value.method === 'qr' || value.method === 'manual') &&
    isInstant(value.scanned_at) &&
    typeof value.ticket_code_hash === 'string' &&
    /^[0-9a-f]{64}$/.test(value.ticket_code_hash)
  );
}

function sameRecord(a: unknown, b: unknown): boolean {
  if (!isLegacyRecord(a) || !isLegacyRecord(b)) return false;
  if (a.updatedAt !== b.updatedAt || a.ciphertext.byteLength !== b.ciphertext.byteLength) return false;
  const ivA = new Uint8Array(a.iv.buffer, a.iv.byteOffset, a.iv.byteLength);
  const ivB = new Uint8Array(b.iv.buffer, b.iv.byteOffset, b.iv.byteLength);
  return ivA.length === ivB.length && ivA.every((byte, index) => byte === ivB[index]);
}

async function legacyDecrypt<T>(key: CryptoKey, record: LegacyEncryptedRecord): Promise<T | null> {
  try {
    const plaintext = await globalThis.crypto.subtle.decrypt(
      { name: 'AES-GCM', iv: new Uint8Array(record.iv) },
      key,
      record.ciphertext,
    );
    return JSON.parse(new TextDecoder().decode(plaintext)) as T;
  } catch {
    return null;
  }
}

async function legacyEncrypt(key: CryptoKey, value: unknown): Promise<LegacyEncryptedRecord> {
  const iv = globalThis.crypto.getRandomValues(new Uint8Array(12));
  const ciphertext = await globalThis.crypto.subtle.encrypt(
    { name: 'AES-GCM', iv },
    key,
    new TextEncoder().encode(JSON.stringify(value)),
  );
  return { iv, ciphertext, updatedAt: new Date().toISOString() };
}

async function readBookkeeping(): Promise<LegacyBookkeeping> {
  const stored = await getOfflineStoreBackend().get<LegacyBookkeeping>('meta', LEGACY_META_KEY);
  return {
    deadlines: isObject(stored?.deadlines) ? { ...stored.deadlines } : {},
    rosterDownloads: isObject(stored?.rosterDownloads) ? { ...stored.rosterDownloads } : {},
    processed: isObject(stored?.processed) ? { ...stored.processed } : {},
    attributionClosed: stored?.attributionClosed === true,
  };
}

function writeBookkeeping(bookkeeping: LegacyBookkeeping): Promise<void> {
  return getOfflineStoreBackend().put('meta', LEGACY_META_KEY, bookkeeping);
}

function isOnline(): boolean {
  return typeof navigator === 'undefined' || navigator.onLine !== false;
}

async function publicEventDeadline(eventId: string): Promise<string | null> {
  if (!isOnline()) return null;
  try {
    const event = await apiFetch<{ ends_at?: string | null }>(`/api/v1/events/${encodeURIComponent(eventId)}`, {
      retryOnTransient: false,
    });
    const endsAt = Date.parse(event?.ends_at ?? '');
    return Number.isFinite(endsAt) ? new Date(endsAt + LEGACY_DEADLINE_GRACE_MS).toISOString() : null;
  } catch {
    return null;
  }
}

function pastDeadline(deadline: string | null | undefined): boolean {
  // Retention ends only at a server-confirmed time (A3).
  return isInstant(deadline) && isServerConfirmed() && offlineNow() >= Date.parse(deadline);
}

async function moveRosters(
  v1: OfflineStoreBackend<LegacyStoreName>,
  key: CryptoKey | null,
  bookkeeping: LegacyBookkeeping,
): Promise<void> {
  const packs = await v1.list<unknown>('packs');
  if (packs.length === 0) return;
  for (const { key: eventId, value } of packs) {
    const envelope = key && isLegacyRecord(value)
      ? await legacyDecrypt<{ pack?: CheckInPackResponse }>(key, value)
      : null;
    const event = envelope?.pack?.event;
    if (event && isInstant(event.sync_closes_at)) {
      bookkeeping.deadlines[eventId] = event.sync_closes_at;
      if (isInstant(event.check_in_closes_at) && offlineNow() < Date.parse(event.check_in_closes_at)) {
        bookkeeping.rosterDownloads[eventId] = event.check_in_closes_at;
      }
    }
  }
  // The deadlines are kept before the v1 rosters go, so a crash loses neither.
  await writeBookkeeping(bookkeeping);
  for (const { key: eventId } of packs) await v1.delete('packs', eventId);
}

async function moveOutbox(
  v1: OfflineStoreBackend<LegacyStoreName>,
  key: CryptoKey,
  bookkeeping: LegacyBookkeeping,
  identity: string | null,
): Promise<void> {
  const blobs = await v1.list<unknown>('outbox');
  const attributable = identity !== null && identity === getOfflineOwner() && !bookkeeping.attributionClosed;
  const deadlineOf = async (eventId: string): Promise<string | null> => {
    const known = bookkeeping.deadlines[eventId];
    if (known) return known;
    const fetched = await publicEventDeadline(eventId);
    if (fetched) bookkeeping.deadlines[eventId] = fetched;
    return fetched;
  };

  const rewrites: Array<{ eventId: string; original: unknown; remaining: unknown[]; total: number }> = [];
  for (const { key: eventId, value } of blobs) {
    if (!isLegacyRecord(value)) continue;
    const entries = await legacyDecrypt<unknown[]>(key, value);
    // Unreadable: stays in v1 untouched (counted as unattributed by never being moved).
    if (!Array.isArray(entries)) continue;
    const remaining: unknown[] = [];
    for (const raw of entries) {
      if (!isLegacyEntry(raw)) {
        // A malformed entry stays in v1 untouched and is never attributed (ADR 3.13).
        remaining.push(raw);
        continue;
      }
      const entry = raw;
      const known = bookkeeping.processed[entry.id];
      if (!known) {
        const deadline = await deadlineOf(entry.event_id);
        if (attributable && identity) {
          if (deadline) {
            await queueLegacyPendingCheckIn({
              entryId: entry.id,
              eventId: entry.event_id,
              ticketId: entry.ticket_id,
              ticketCodeHash: entry.ticket_code_hash,
              method: entry.method,
              scannedAt: entry.scanned_at,
              syncClosesAt: deadline,
            });
            bookkeeping.processed[entry.id] = { state: 'moved', owner: identity, eventId: entry.event_id, deadline };
          } else {
            bookkeeping.processed[entry.id] = { state: 'attributed', owner: identity, eventId: entry.event_id, deadline: null };
          }
        } else {
          bookkeeping.processed[entry.id] = { state: 'unattributed', eventId: entry.event_id, deadline };
        }
      } else if (known.state === 'attributed' && known.owner === getOfflineOwner()) {
        // Attributed earlier without a deadline: written as soon as one is known, for that owner only.
        const deadline = await deadlineOf(entry.event_id);
        if (deadline) {
          await queueLegacyPendingCheckIn({
            entryId: entry.id,
            eventId: entry.event_id,
            ticketId: entry.ticket_id,
            ticketCodeHash: entry.ticket_code_hash,
            method: entry.method,
            scannedAt: entry.scanned_at,
            syncClosesAt: deadline,
          });
          bookkeeping.processed[entry.id] = { state: 'moved', owner: known.owner, eventId: entry.event_id, deadline };
        }
      } else if (known.state === 'unattributed' && !known.deadline) {
        const deadline = bookkeeping.deadlines[entry.event_id];
        if (deadline) bookkeeping.processed[entry.id] = { ...known, deadline };
      }
      const state = bookkeeping.processed[entry.id];
      const deadline = state?.deadline ?? bookkeeping.deadlines[entry.event_id] ?? null;
      if (state?.state !== 'moved' && !pastDeadline(deadline)) remaining.push(entry);
    }
    rewrites.push({ eventId, original: value, remaining, total: entries.length });
  }
  // v2 records first, bookkeeping next, the v1 rewrite last: a crash can duplicate, never lose.
  await writeBookkeeping(bookkeeping);
  for (const rewrite of rewrites) {
    if (rewrite.remaining.length === rewrite.total) continue;
    const next = rewrite.remaining.length > 0 ? await legacyEncrypt(key, rewrite.remaining) : null;
    await v1.transaction(['outbox'], async (tx) => {
      const current = await tx.get<unknown>('outbox', rewrite.eventId);
      // A pre-update tab appended meanwhile: keep its blob; the next move starts over.
      if (!sameRecord(current, rewrite.original)) return;
      if (next) await tx.put('outbox', rewrite.eventId, next);
      else await tx.delete('outbox', rewrite.eventId);
    });
  }
}

/** The automatic v2 roster download for moved v1 rosters, only while check-in is open (A1). */
async function downloadRememberedRosters(bookkeeping: LegacyBookkeeping): Promise<boolean> {
  let changed = false;
  for (const [eventId, closesAt] of Object.entries(bookkeeping.rosterDownloads)) {
    if (!(offlineNow() < Date.parse(closesAt))) {
      delete bookkeeping.rosterDownloads[eventId];
      changed = true;
      continue;
    }
    if (!isOnline() || !getOfflineOwner()) continue;
    try {
      await saveOfflinePack(await getEventCheckInPack(eventId));
      delete bookkeeping.rosterDownloads[eventId];
      changed = true;
    } catch (err) {
      // No access, closed or gone: no roster for this event; transient errors try again later.
      if (err instanceof ApiError && err.status >= 400 && err.status < 500 && err.status !== 408 && err.status !== 429) {
        delete bookkeeping.rosterDownloads[eventId];
        changed = true;
      }
    }
  }
  return changed;
}

async function runMove(identity: string | null): Promise<LegacyMoveResult> {
  const v1 = getLegacyBackend();
  const v1Exists = await v1.exists();
  const bookkeeping = await readBookkeeping();
  if (!v1Exists) {
    if (Object.keys(bookkeeping.rosterDownloads).length > 0 && (await downloadRememberedRosters(bookkeeping))) {
      await writeBookkeeping(bookkeeping);
    }
    return 'none';
  }
  // The tab and the server disagree on the account: a transition is running; the next page moves.
  if (identity !== null && identity !== getOfflineOwner()) return 'skipped';
  const stored = await v1.get<unknown>('keys', LEGACY_KEY_ID);
  const key = isObject(stored) && typeof stored.type === 'string' ? (stored as unknown as CryptoKey) : null;
  await moveRosters(v1, key, bookkeeping);
  if (key) await moveOutbox(v1, key, bookkeeping, identity);
  if (await downloadRememberedRosters(bookkeeping)) await writeBookkeeping(bookkeeping);
  const left = (await v1.list<unknown>('packs')).length + (await v1.list<unknown>('outbox')).length;
  if (left === 0) {
    await v1.destroy();
    if (Object.keys(bookkeeping.rosterDownloads).length === 0) {
      await getOfflineStoreBackend().delete('meta', LEGACY_META_KEY);
    } else {
      await writeBookkeeping({ ...bookkeeping, processed: {}, deadlines: {} });
    }
  }
  return 'moved';
}

let runningMove: Promise<LegacyMoveResult> | null = null;

/** Whether a move has anything to do: v1 data, or a remembered v2 roster download. */
async function hasLegacyWork(): Promise<boolean> {
  if (await getLegacyBackend().exists()) return true;
  const stored = await getOfflineStoreBackend().get<LegacyBookkeeping>('meta', LEGACY_META_KEY);
  return isObject(stored?.rosterDownloads) && Object.keys(stored.rosterDownloads).length > 0;
}

/**
 * Moves v1 data under `identity`: the signed-in user a fresh bootstrap reported, or `null` when
 * it showed nobody (guest, chooser, suspended). Single-flight through the Web Lock
 * `fcaj-offline-legacy-move` where available; idempotent otherwise. Without v1 data nothing is
 * locked or written.
 */
export function runLegacyMove(identity: string | null): Promise<LegacyMoveResult> {
  if (runningMove) return runningMove;
  const locked = (): Promise<LegacyMoveResult> => {
    const locks = typeof navigator === 'undefined' ? undefined : navigator.locks;
    if (!locks || typeof locks.request !== 'function') return runMove(identity);
    return locks.request('fcaj-offline-legacy-move', () => runMove(identity)) as unknown as Promise<LegacyMoveResult>;
  };
  const run = hasLegacyWork()
    .then((work): Promise<LegacyMoveResult> | LegacyMoveResult => (work ? locked() : 'none'))
    .catch((): LegacyMoveResult => 'failed')
    .finally(() => {
      if (runningMove === run) runningMove = null;
    });
  runningMove = run;
  return run;
}

/** Whether a v1 database exists (checking creates nothing). */
export async function hasLegacyOfflineData(): Promise<boolean> {
  try {
    return await getLegacyBackend().exists();
  } catch {
    return false;
  }
}

/** ADR 3.10.6 step 5: no later v1 entry is attributed after an operation went ahead unmoved. */
export async function closeLegacyAttribution(): Promise<void> {
  try {
    const bookkeeping = await readBookkeeping();
    if (bookkeeping.attributionClosed) return;
    await writeBookkeeping({ ...bookkeeping, attributionClosed: true });
  } catch {
    // Best effort.
  }
}

function identityOf(boot: BootstrapAuthResult): string | null {
  if (!boot.authenticated || !boot.user) return null;
  if (boot.user.status === 'suspended' || boot.user.status === 'deactivated') return null;
  return boot.user.id;
}

/**
 * Before an account operation and when a check-in page opens: a fresh bootstrap, then the move
 * under the identity it shows. Without a successful move, attribution closes.
 */
export async function runLegacyMoveWithFreshBootstrap(): Promise<LegacyMoveResult> {
  if (!(await hasLegacyOfflineData())) return 'none';
  let boot: BootstrapAuthResult;
  try {
    boot = await bootstrapAuth({ forceRefresh: true });
  } catch {
    await closeLegacyAttribution();
    return 'failed';
  }
  const result = await runLegacyMove(identityOf(boot));
  if (result === 'failed' || result === 'skipped') await closeLegacyAttribution();
  return result;
}

/** After the first bootstrap of a page load (that bootstrap is the fresh one). */
export function runLegacyMoveAfterBootstrap(boot: BootstrapAuthResult): Promise<LegacyMoveResult> {
  // Also runs without v1 data: a remembered v2 roster download may still be due.
  return runLegacyMove(identityOf(boot));
}

/** Test helper. */
export function resetLegacyMoveForTests(): void {
  runningMove = null;
  legacyBackend = null;
}
