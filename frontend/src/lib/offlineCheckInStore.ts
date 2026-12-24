/**
 * Offline check-in store v2 (ADR-multi-account 3.10, the user's decision R1-R10, revision 4 A1,
 * A3, A5, A13, A15).
 *
 * Two data classes live in IndexedDB `eventhub-offline-check-in-v2`:
 *
 * - Attendee rosters (check-in packs) are session-bound: encrypted with the owner's roster key,
 *   usable only while their owner is this browser's active account with a valid session and the
 *   event's check-in is open, and purged by the rules of ADR 3.10.4.
 * - Pending check-ins are business records bound to the account that scanned them (R1): one
 *   minimized record per scan, encrypted with the owner's pending key and an AAD over class,
 *   owner, event, entry and deadline. They leave the device through three exits only (3.10.3):
 *   a sync answer for that entry, the owner's audited discard, and retention end. A record that
 *   fails its shape or AAD check moves to `quarantine`; it is never deleted early or reassigned.
 *
 * The owner is always this tab's server-confirmed identity (`accountContext`); callers cannot
 * name one. Anonymous, unknown or blocked tabs read nothing (R2). Retention and roster purges are
 * owner-agnostic and read plaintext metadata only. This module exports no "clear everything"
 * function; tests reset state through the injected backend.
 */
import {
  ANONYMOUS_ACCOUNT_CONTEXT,
  getCurrentAccountContext,
  isAccountContextBlocked,
  isValidAccountContextValue,
} from './accountContext';
import { bootstrapAuth } from './csrf';
import {
  adoptPersistedServerClockOffset,
  currentServerClockOffset,
  isServerConfirmed,
  offlineNow,
} from './offlineClock';
import { warmOfflineCheckInGuard } from './offlineGuardPresenter';
import {
  getOfflineSessionConfirmer,
  getRosterValidUntil,
  knownRosterDeadlines,
  noteOwnerSessionExpiry,
  setRosterDeadlineListener,
} from './offlineSession';
import {
  getOfflineStoreBackend,
  isOfflineStorageUnavailableError,
  OfflineStorageUnavailableError,
  type OfflineStoreBackend,
  type OfflineStoreEntry,
} from './offlineStoreBackend';
import { formatTicketId, isValidTicketQrPayload, normalizeTicketIdInput } from './tickets';
import type {
  CheckInCredential,
  CheckInPackEntryView,
  CheckInPackResponse,
  CheckInResponse,
  SyncCheckInsResponse,
  ViewerParticipationType,
} from '../types/api';

const KEYS_STORE = 'keys';
const ROSTERS_STORE = 'rosters';
const PENDING_STORE = 'pending';
const QUARANTINE_STORE = 'quarantine';
const OWNER_STATE_STORE = 'owner_state';
const META_STORE = 'meta';
const META_OFFSET_KEY = 'serverClockOffsetMs';

const AAD_PREFIX = 'eventhub:offline-checkin:v2';
const EVENT_ID_PATTERN = /^[A-Za-z0-9-]{1,64}$/;
const ENTRY_ID_PATTERN = /^[A-Za-z0-9-]{1,128}$/;
const TICKET_HASH_PATTERN = /^[0-9a-f]{64}$/;

export const OFFLINE_STORAGE_UNAVAILABLE_MESSAGE = 'This device cannot store offline check-ins.';

// ---------------------------------------------------------------------------------------------
// Public types
// ---------------------------------------------------------------------------------------------

export interface OfflinePackSummary {
  eventId: string;
  downloadedAt: string;
  generatedAt: string;
  totalEntries: number;
  /** The active owner's pending check-ins for this event. */
  pendingSyncCount: number;
  syncClosesAt: string;
}

export interface OfflineMaskedGuestMatch {
  ticket_code_hash: string;
  participant_name: string;
  masked_email: string;
  affiliation: string | null;
  participation_type: ViewerParticipationType;
  checked_in_at: string | null;
}

export type OfflineVerificationResult =
  | { kind: 'verified'; response: CheckInResponse; queued: { entryId: string | null } }
  | { kind: 'error'; code: string; message: string };

/** One of the active owner's pending check-ins, decrypted. */
export interface OwnPendingCheckIn {
  entryId: string;
  eventId: string;
  queuedAt: string;
  syncClosesAt: string;
  ticketId: string;
  ticketCodeHash: string;
  method: 'qr' | 'manual';
  scannedAt: string;
}

export interface OwnPendingEventSummary {
  eventId: string;
  count: number;
  /** The earliest deadline among these records. */
  syncClosesAt: string | null;
}

export interface OwnPendingSummary {
  count: number;
  syncClosesAt: string | null;
  events: OwnPendingEventSummary[];
}

export interface OwnQuarantineSummary {
  count: number;
  events: Array<{ eventId: string; count: number }>;
}

export interface QueuePendingCheckInInput {
  eventId: string;
  ticketId: string;
  ticketCodeHash: string;
  method: 'qr' | 'manual';
  scannedAt: string;
  /** Copied from the owner's roster (`pack.event.sync_closes_at`); never changed afterwards. */
  syncClosesAt: string;
}

/** The tab has no server-confirmed account, so nothing can be stored or read for it. */
export class OfflineOwnerUnknownError extends Error {
  constructor() {
    super('Reconnect and sign in again to use offline check-in.');
    this.name = 'OfflineOwnerUnknownError';
  }
}

// ---------------------------------------------------------------------------------------------
// Stored shapes
// ---------------------------------------------------------------------------------------------

interface StoredKey {
  id: string;
  key: CryptoKey;
  createdAt: string;
}

interface StoredRoster {
  v: 2;
  ownerPid: string;
  eventId: string;
  keyId: string;
  iv: Uint8Array;
  ciphertext: ArrayBuffer;
  checkInClosesAt: string;
  syncClosesAt: string;
}

interface RosterEnvelope {
  pack: CheckInPackResponse;
  downloadedAt: string;
}

interface StoredPending {
  v: 2;
  ownerPid: string;
  eventId: string;
  entryId: string;
  queuedAt: string;
  syncClosesAt: string;
  keyId: string;
  iv: Uint8Array;
  ciphertext: ArrayBuffer;
}

/** The encrypted part of a pending check-in: what the sync API needs, no attendee data (R5). */
interface PendingPayload {
  ticket_id: string;
  ticket_code_hash: string;
  method: 'qr' | 'manual';
  scanned_at: string;
}

type QuarantineReason = 'shape' | 'aad' | 'key_missing';

interface QuarantineEntry {
  originalStore: 'pending';
  originalKey: string;
  record: unknown;
  reason: QuarantineReason;
  quarantinedAt: string;
  /** Only when the record and its key agree on the owner; nobody else sees it. */
  ownerPid: string | null;
  eventId: string | null;
  /** Plaintext deadline as found (may have been tampered with). */
  syncClosesAt: string | null;
  /** The event's server deadline (`ends_at` + 24 h) once fetched; `gone` after a 404. */
  eventDeadline: string | null;
}

interface OwnerState {
  rosterValidUntil: number;
}

interface MemoryRoster {
  ownerPid: string;
  eventId: string;
  envelope: RosterEnvelope;
  checkInClosesAt: string;
  syncClosesAt: string;
  rosterValidUntil: number;
}

// ---------------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------------

function isObject(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null;
}

function isInstant(value: unknown): value is string {
  return typeof value === 'string' && Number.isFinite(Date.parse(value));
}

function isBytes(value: unknown): value is Uint8Array {
  return ArrayBuffer.isView(value);
}

function isArrayBuffer(value: unknown): value is ArrayBuffer {
  return Object.prototype.toString.call(value) === '[object ArrayBuffer]';
}

function isOwnerPid(value: unknown): value is string {
  return isValidAccountContextValue(value) && value !== ANONYMOUS_ACCOUNT_CONTEXT;
}

function isEventId(value: unknown): value is string {
  return typeof value === 'string' && EVENT_ID_PATTERN.test(value);
}

function isStoredKey(value: unknown): value is StoredKey {
  return isObject(value) && typeof value.id === 'string' && isObject(value.key);
}

function subtle(): SubtleCrypto {
  const crypto = globalThis.crypto?.subtle;
  if (!crypto) {
    throw new OfflineStorageUnavailableError(
      'Offline check-in needs Web Crypto, which this browser only offers on secure (HTTPS) pages.',
    );
  }
  return crypto;
}

function randomId(): string {
  if (typeof globalThis.crypto?.randomUUID === 'function') return globalThis.crypto.randomUUID();
  const bytes = globalThis.crypto.getRandomValues(new Uint8Array(16));
  return Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
}

function nowIso(): string {
  return new Date(offlineNow()).toISOString();
}

const rosterKey = (owner: string, eventId: string) => `${owner}:${eventId}`;
const pendingKey = (owner: string, eventId: string, entryId: string) => `${owner}:${eventId}:${entryId}`;
const quarantineKey = (originalKey: string) => `${PENDING_STORE}:${originalKey}`;
const keyName = (kind: 'roster' | 'pending', owner: string) => `${kind}:${owner}`;
const rosterAad = (owner: string, eventId: string) => `${AAD_PREFIX}:roster:${owner}:${eventId}`;
const pendingAad = (owner: string, eventId: string, entryId: string, syncClosesAt: string) =>
  `${AAD_PREFIX}:pending:${owner}:${eventId}:${entryId}:${syncClosesAt}`;

function parsePendingKey(key: string): { owner: string; eventId: string; entryId: string } | null {
  const parts = key.split(':');
  if (parts.length !== 3) return null;
  const [owner, eventId, entryId] = parts;
  if (!isOwnerPid(owner) || !isEventId(eventId) || !ENTRY_ID_PATTERN.test(entryId)) return null;
  return { owner, eventId, entryId };
}

function parseRosterKey(key: string): { owner: string; eventId: string } | null {
  const parts = key.split(':');
  if (parts.length !== 2) return null;
  const [owner, eventId] = parts;
  if (!isOwnerPid(owner) || !isEventId(eventId)) return null;
  return { owner, eventId };
}

function isPendingShape(
  value: unknown,
  key: { owner: string; eventId: string; entryId: string },
): value is StoredPending {
  return (
    isObject(value) &&
    value.v === 2 &&
    value.ownerPid === key.owner &&
    value.eventId === key.eventId &&
    value.entryId === key.entryId &&
    isInstant(value.queuedAt) &&
    isInstant(value.syncClosesAt) &&
    typeof value.keyId === 'string' &&
    isBytes(value.iv) &&
    isArrayBuffer(value.ciphertext)
  );
}

function isPayloadShape(value: unknown): value is PendingPayload {
  return (
    isObject(value) &&
    typeof value.ticket_id === 'string' &&
    value.ticket_id.length > 0 &&
    typeof value.ticket_code_hash === 'string' &&
    TICKET_HASH_PATTERN.test(value.ticket_code_hash) &&
    (value.method === 'qr' || value.method === 'manual') &&
    isInstant(value.scanned_at)
  );
}

function isRosterShape(value: unknown, owner: string, eventId: string): value is StoredRoster {
  return (
    isObject(value) &&
    value.v === 2 &&
    value.ownerPid === owner &&
    value.eventId === eventId &&
    typeof value.keyId === 'string' &&
    isBytes(value.iv) &&
    isArrayBuffer(value.ciphertext) &&
    isInstant(value.checkInClosesAt) &&
    isInstant(value.syncClosesAt)
  );
}

function isEnvelopeShape(value: unknown, eventId: string): value is RosterEnvelope {
  return (
    isObject(value) &&
    typeof value.downloadedAt === 'string' &&
    isObject(value.pack) &&
    isObject(value.pack.event) &&
    value.pack.event.id === eventId &&
    Array.isArray(value.pack.entries)
  );
}

async function encrypt(key: CryptoKey, aad: string, value: unknown): Promise<{ iv: Uint8Array; ciphertext: ArrayBuffer }> {
  const iv = globalThis.crypto.getRandomValues(new Uint8Array(12));
  const ciphertext = await subtle().encrypt(
    { name: 'AES-GCM', iv, additionalData: new TextEncoder().encode(aad) },
    key,
    new TextEncoder().encode(JSON.stringify(value)),
  );
  return { iv, ciphertext };
}

async function decrypt<T>(key: CryptoKey, aad: string, iv: Uint8Array, ciphertext: ArrayBuffer): Promise<T | null> {
  try {
    const plaintext = await subtle().decrypt(
      { name: 'AES-GCM', iv: new Uint8Array(iv), additionalData: new TextEncoder().encode(aad) },
      key,
      ciphertext,
    );
    return JSON.parse(new TextDecoder().decode(plaintext)) as T;
  } catch {
    return null;
  }
}

function currentOwner(): string | null {
  if (isAccountContextBlocked()) return null;
  const current = getCurrentAccountContext();
  return isOwnerPid(current) ? current : null;
}

function requireOwner(): string {
  const owner = currentOwner();
  if (!owner) throw new OfflineOwnerUnknownError();
  return owner;
}

function isOnline(): boolean {
  return typeof navigator === 'undefined' || navigator.onLine !== false;
}

async function listSafely<T>(
  backend: OfflineStoreBackend,
  store: Parameters<OfflineStoreBackend['list']>[0],
  prefix?: string,
): Promise<Array<OfflineStoreEntry<T>>> {
  try {
    return await backend.list<T>(store, prefix);
  } catch {
    return [];
  }
}

// Change notifications (account menu notice, check-in pages).

const listeners = new Set<() => void>();

export function subscribeOfflineCheckIns(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function notify(): void {
  for (const listener of Array.from(listeners)) listener();
}

// ---------------------------------------------------------------------------------------------
// Keys (two per owner, non-extractable AES-GCM-256, never exported or shared; R5)
// ---------------------------------------------------------------------------------------------

/** The owner's key, or `null` when there is none. A failed read rejects (it is not "no key"). */
async function readOwnerKey(
  backend: OfflineStoreBackend,
  kind: 'roster' | 'pending',
  owner: string,
): Promise<StoredKey | null> {
  const stored = await backend.get<StoredKey>(KEYS_STORE, keyName(kind, owner));
  return isStoredKey(stored) ? stored : null;
}

async function ensureOwnerKey(
  backend: OfflineStoreBackend,
  kind: 'roster' | 'pending',
  owner: string,
): Promise<StoredKey> {
  const existing = await readOwnerKey(backend, kind, owner);
  if (existing) return existing;
  const generated: StoredKey = {
    id: randomId(),
    key: await subtle().generateKey({ name: 'AES-GCM', length: 256 }, false, ['encrypt', 'decrypt']),
    createdAt: nowIso(),
  };
  // Another tab may have created the key meanwhile: keep the first one, or records written with
  // it would become unreadable.
  return backend.transaction([KEYS_STORE], async (tx) => {
    const raced = await tx.get<StoredKey>(KEYS_STORE, keyName(kind, owner));
    if (isStoredKey(raced)) return raced;
    await tx.put(KEYS_STORE, keyName(kind, owner), generated);
    return generated;
  });
}

// ---------------------------------------------------------------------------------------------
// The only deletion paths of pending check-ins (ADR 3.10.3; scanned by a Vitest test)
// ---------------------------------------------------------------------------------------------

type PendingExit = 'sync_result' | 'owner_discard' | 'retention_end';
const PENDING_EXITS: ReadonlySet<PendingExit> = new Set(['sync_result', 'owner_discard', 'retention_end']);

/** Deletes pending check-ins through one of the three exits. */
async function removePendingRecords(
  backend: OfflineStoreBackend,
  keys: readonly string[],
  exit: PendingExit,
): Promise<number> {
  if (!PENDING_EXITS.has(exit)) throw new Error('Pending check-ins leave only through the three exits.');
  if (keys.length === 0) return 0;
  return backend.transaction([PENDING_STORE], async (tx) => {
    let removed = 0;
    for (const key of keys) {
      if ((await tx.get(PENDING_STORE, key)) === undefined) continue;
      await tx.delete(PENDING_STORE, key);
      removed += 1;
    }
    return removed;
  });
}

/** Quarantined check-ins leave only at retention end (they cannot be synced; A13). */
async function removeQuarantinedRecords(
  backend: OfflineStoreBackend,
  keys: readonly string[],
  exit: 'retention_end',
): Promise<number> {
  if (exit !== 'retention_end') throw new Error('Quarantined check-ins leave only at retention end.');
  if (keys.length === 0) return 0;
  return backend.transaction([QUARANTINE_STORE], async (tx) => {
    let removed = 0;
    for (const key of keys) {
      if ((await tx.get(QUARANTINE_STORE, key)) === undefined) continue;
      await tx.delete(QUARANTINE_STORE, key);
      removed += 1;
    }
    return removed;
  });
}

/**
 * Moves an unreadable pending record to `quarantine` as found, in one transaction: it is never
 * deleted early, never shown to another account and never reassigned (R1, R10).
 */
async function quarantinePendingRecord(
  backend: OfflineStoreBackend,
  key: string,
  reason: QuarantineReason,
): Promise<void> {
  try {
    await backend.transaction([PENDING_STORE, QUARANTINE_STORE], async (tx) => {
      const record = await tx.get<unknown>(PENDING_STORE, key);
      if (record === undefined) return;
      const parsed = parsePendingKey(key);
      const fields = isObject(record) ? record : {};
      const entry: QuarantineEntry = {
        originalStore: 'pending',
        originalKey: key,
        record,
        reason,
        quarantinedAt: nowIso(),
        ownerPid: parsed && fields.ownerPid === parsed.owner ? parsed.owner : null,
        eventId: parsed?.eventId ?? (isEventId(fields.eventId) ? fields.eventId : null),
        syncClosesAt: isInstant(fields.syncClosesAt) ? fields.syncClosesAt : null,
        eventDeadline: null,
      };
      await tx.put(QUARANTINE_STORE, quarantineKey(key), entry);
      await tx.delete(PENDING_STORE, key);
    });
    // No content: ticket data never reaches the console (ADR 3.12).
    console.warn('Offline check-in store: a record could not be read and was moved to quarantine.');
  } catch {
    // The record stays where it is; the next read tries again.
  }
}

/** The pending key lives until its owner has no pending or quarantined record left. */
async function releasePendingKeyIfUnused(backend: OfflineStoreBackend, owner: string): Promise<void> {
  try {
    if (!(await readOwnerKey(backend, 'pending', owner))) return;
    await backend.transaction([PENDING_STORE, QUARANTINE_STORE, KEYS_STORE], async (tx) => {
      if ((await tx.list(PENDING_STORE, `${owner}:`)).length > 0) return;
      if ((await tx.list(QUARANTINE_STORE, `${PENDING_STORE}:${owner}:`)).length > 0) return;
      await tx.delete(KEYS_STORE, keyName('pending', owner));
    });
  } catch {
    // Kept until the next cleanup.
  }
}

// ---------------------------------------------------------------------------------------------
// Session deadlines of roster owners (ADR 3.10.4; recorded by `offlineSession` on every page)
// ---------------------------------------------------------------------------------------------

// A deadline learned while the store is loaded moves the owner's persisted one at once; deadlines
// learned before it loaded are applied when it opens (`runMaintenance`).
setRosterDeadlineListener((ownerPid, until) => {
  for (const roster of memoryRosters.values()) {
    if (roster.ownerPid === ownerPid) roster.rosterValidUntil = until;
  }
  void updateOwnerState(ownerPid, until);
});

async function updateOwnerState(owner: string, until: number): Promise<void> {
  const backend = getOfflineStoreBackend();
  try {
    // Owner state exists only while the owner has rosters; never create the database here.
    const current = await backend.get<OwnerState>(OWNER_STATE_STORE, owner);
    if (!current || current.rosterValidUntil === until) return;
    await backend.transaction([OWNER_STATE_STORE], async (tx) => {
      if (!(await tx.get<OwnerState>(OWNER_STATE_STORE, owner))) return;
      await tx.put(OWNER_STATE_STORE, owner, { rosterValidUntil: until } satisfies OwnerState);
    });
  } catch {
    // The previous deadline stays (fail closed).
  }
}

async function resolveRosterValidUntil(owner: string): Promise<number> {
  const known = getRosterValidUntil(owner);
  if (known !== undefined) return known;
  try {
    const boot = await bootstrapAuth();
    if (boot.authenticated && boot.user?.id === owner) {
      noteOwnerSessionExpiry(owner, boot.session_expires_in);
    }
  } catch {
    // Unknown session lifetime.
  }
  // Without a known session lifetime the roster fails closed: it is purged at the next check.
  return getRosterValidUntil(owner) ?? offlineNow();
}

// ---------------------------------------------------------------------------------------------
// Rosters (session-bound; R4)
// ---------------------------------------------------------------------------------------------

/** Rosters kept in page memory when IndexedDB is unavailable (A15); never pending check-ins. */
const memoryRosters = new Map<string, MemoryRoster>();

function rosterWindowClosed(checkInClosesAt: string, syncClosesAt: string, now: number): boolean {
  return now >= Date.parse(checkInClosesAt) || now >= Date.parse(syncClosesAt);
}

function summaryFor(eventId: string, envelope: RosterEnvelope, pendingSyncCount: number): OfflinePackSummary {
  return {
    eventId,
    downloadedAt: envelope.downloadedAt,
    generatedAt: envelope.pack.generated_at,
    totalEntries: envelope.pack.entries.length,
    pendingSyncCount,
    syncClosesAt: envelope.pack.event.sync_closes_at,
  };
}

async function writeRoster(
  backend: OfflineStoreBackend,
  owner: string,
  envelope: RosterEnvelope,
  rosterValidUntil: number,
): Promise<void> {
  const eventId = envelope.pack.event.id;
  for (let attempt = 0; attempt < 3; attempt += 1) {
    const key = await ensureOwnerKey(backend, 'roster', owner);
    const { iv, ciphertext } = await encrypt(key.key, rosterAad(owner, eventId), envelope);
    const record: StoredRoster = {
      v: 2,
      ownerPid: owner,
      eventId,
      keyId: key.id,
      iv,
      ciphertext,
      checkInClosesAt: envelope.pack.event.check_in_closes_at,
      syncClosesAt: envelope.pack.event.sync_closes_at,
    };
    const offset = currentServerClockOffset();
    const written = await backend.transaction(
      [KEYS_STORE, ROSTERS_STORE, OWNER_STATE_STORE, META_STORE],
      async (tx) => {
        const current = await tx.get<StoredKey>(KEYS_STORE, keyName('roster', owner));
        // The key was purged meanwhile: encrypt again with the new one.
        if (!isStoredKey(current) || current.id !== key.id) return false;
        await tx.put(ROSTERS_STORE, rosterKey(owner, eventId), record);
        await tx.put(OWNER_STATE_STORE, owner, { rosterValidUntil } satisfies OwnerState);
        if (offset !== null) await tx.put(META_STORE, META_OFFSET_KEY, offset);
        return true;
      },
    );
    if (written) return;
  }
  throw new Error('The offline attendee list could not be saved. Try again.');
}

/**
 * Deletes rosters (and the roster key and owner state of owners left without one). Reads only
 * plaintext keys, never decrypts, and never touches pending check-ins.
 */
async function purgeRosterEntries(
  backend: OfflineStoreBackend,
  shouldPurge: (owner: string, eventId: string | null) => boolean,
): Promise<number> {
  let purged = 0;
  for (const [key, roster] of Array.from(memoryRosters.entries())) {
    if (shouldPurge(roster.ownerPid, roster.eventId)) {
      memoryRosters.delete(key);
      purged += 1;
    }
  }
  const rosters = await listSafely<unknown>(backend, ROSTERS_STORE);
  const rosterKeys = await listSafely<unknown>(backend, KEYS_STORE, 'roster:');
  const states = await listSafely<unknown>(backend, OWNER_STATE_STORE);
  const doomed: string[] = [];
  const keptOwners = new Set<string>();
  for (const { key } of rosters) {
    const parsed = parseRosterKey(key);
    // A roster under a malformed key belongs to nobody: it goes too.
    if (!parsed || shouldPurge(parsed.owner, parsed.eventId)) doomed.push(key);
    else keptOwners.add(parsed.owner);
  }
  const owners = new Set<string>();
  for (const { key } of rosters) {
    const parsed = parseRosterKey(key);
    if (parsed) owners.add(parsed.owner);
  }
  for (const { key } of rosterKeys) owners.add(key.slice('roster:'.length));
  for (const { key } of states) owners.add(key);
  // Owners left without a roster lose their roster key and owner state (crash leftovers too).
  const ownersLeftBare = Array.from(owners).filter((owner) => !keptOwners.has(owner));
  if (doomed.length === 0 && ownersLeftBare.length === 0) return purged;
  try {
    await backend.transaction([ROSTERS_STORE, KEYS_STORE, OWNER_STATE_STORE], async (tx) => {
      for (const key of doomed) await tx.delete(ROSTERS_STORE, key);
      for (const owner of owners) {
        if ((await tx.list(ROSTERS_STORE, `${owner}:`)).length > 0) continue;
        // The roster key lives exactly as long as its owner's rosters (ADR 3.10.2).
        await tx.delete(KEYS_STORE, keyName('roster', owner));
        await tx.delete(OWNER_STATE_STORE, owner);
      }
    });
    purged += doomed.length;
  } catch {
    // Retried by the next check.
  }
  return purged;
}

async function runPurge(shouldPurge: (owner: string, eventId: string | null) => boolean): Promise<void> {
  const purged = await purgeRosterEntries(getOfflineStoreBackend(), shouldPurge);
  if (purged > 0) notify();
}

/** Purges one owner's rosters, or every roster on the device (`'all'`). */
export function purgeRosters(target: string | 'all'): Promise<void> {
  return runPurge((owner) => target === 'all' || owner === target);
}

/**
 * A roster exists only while its owner is the browser's active account (INV-17): every roster
 * of another owner goes. `null` (signed out, suspended, deactivated, chooser) purges them all.
 */
export function purgeRostersNotOwnedBy(activeOwner: string | null): Promise<void> {
  return runPurge((owner) => owner !== activeOwner);
}

/** "Remove offline pack", kiosk actions and lost event access: the active owner's roster only. */
export async function deleteOfflinePack(eventId: string): Promise<void> {
  const owner = currentOwner();
  if (!owner || !isEventId(eventId)) return;
  await runPurge((rosterOwner, rosterEvent) => rosterOwner === owner && rosterEvent === eventId);
}

async function readOwnRoster(owner: string, eventId: string): Promise<RosterEnvelope | null> {
  const now = offlineNow();
  const inMemory = memoryRosters.get(rosterKey(owner, eventId));
  if (inMemory) {
    if (
      rosterWindowClosed(inMemory.checkInClosesAt, inMemory.syncClosesAt, now) ||
      now >= inMemory.rosterValidUntil
    ) {
      memoryRosters.delete(rosterKey(owner, eventId));
      notify();
      return null;
    }
    return inMemory.envelope;
  }
  const backend = getOfflineStoreBackend();
  let stored: unknown;
  let state: OwnerState | undefined;
  try {
    stored = await backend.get<unknown>(ROSTERS_STORE, rosterKey(owner, eventId));
    if (stored === undefined) return null;
    state = await backend.get<OwnerState>(OWNER_STATE_STORE, owner);
  } catch {
    return null;
  }
  const purgeThis = async () => {
    await runPurge((rosterOwner, rosterEvent) => rosterOwner === owner && rosterEvent === eventId);
    return null;
  };
  if (!isRosterShape(stored, owner, eventId)) return purgeThis();
  if (rosterWindowClosed(stored.checkInClosesAt, stored.syncClosesAt, now)) return purgeThis();
  if (!state || typeof state.rosterValidUntil !== 'number') return purgeThis();
  if (now >= state.rosterValidUntil) {
    // Offline the roster fails closed; online a bootstrap decides first (maintenance).
    if (!isOnline()) return purgeThis();
    return null;
  }
  let key: StoredKey | null;
  try {
    key = await readOwnerKey(backend, 'roster', owner);
  } catch {
    return null;
  }
  if (!key || key.id !== stored.keyId) return purgeThis();
  const envelope = await decrypt<RosterEnvelope>(key.key, rosterAad(owner, eventId), stored.iv, stored.ciphertext);
  if (!isEnvelopeShape(envelope, eventId)) return purgeThis();
  return envelope;
}

// ---------------------------------------------------------------------------------------------
// Store open and maintenance (retention and roster checks at every open and on a timer)
// ---------------------------------------------------------------------------------------------

const openedBackends = new WeakMap<OfflineStoreBackend, Promise<void>>();

function ensureStoreOpened(): Promise<void> {
  const backend = getOfflineStoreBackend();
  let opened = openedBackends.get(backend);
  if (!opened) {
    opened = runMaintenance(backend, false).catch(() => undefined);
    openedBackends.set(backend, opened);
  }
  return opened;
}

function quarantineDeadline(entry: QuarantineEntry): number | null {
  const candidates: number[] = [];
  if (isInstant(entry.syncClosesAt)) candidates.push(Date.parse(entry.syncClosesAt));
  if (entry.eventDeadline === 'gone') candidates.push(Date.parse(entry.quarantinedAt));
  else if (isInstant(entry.eventDeadline)) candidates.push(Date.parse(entry.eventDeadline));
  // No event and no deadline: the server could never accept it.
  if (candidates.length === 0 && !entry.eventId && isInstant(entry.quarantinedAt)) {
    candidates.push(Date.parse(entry.quarantinedAt));
  }
  return candidates.length > 0 ? Math.min(...candidates) : null;
}

/**
 * Retention end (ADR 3.10.3 as amended by A3): only while the time is server-confirmed in this
 * page session. Offline, records past their local deadline stay (hidden from sync).
 */
async function runRetention(backend: OfflineStoreBackend): Promise<boolean> {
  if (!isServerConfirmed()) return false;
  const now = offlineNow();
  const pending = await listSafely<unknown>(backend, PENDING_STORE);
  const expired: string[] = [];
  const owners = new Set<string>();
  for (const { key, value } of pending) {
    const parsed = parsePendingKey(key);
    if (!parsed || !isPendingShape(value, parsed)) {
      await quarantinePendingRecord(backend, key, 'shape');
      continue;
    }
    if (now >= Date.parse(value.syncClosesAt)) {
      expired.push(key);
      owners.add(parsed.owner);
    }
  }
  const quarantined = await listSafely<QuarantineEntry>(backend, QUARANTINE_STORE);
  const quarantineExpired: string[] = [];
  for (const { key, value } of quarantined) {
    const deadline = isObject(value) ? quarantineDeadline(value) : null;
    if (deadline !== null && now >= deadline) {
      quarantineExpired.push(key);
      const parsed = parsePendingKey(key.slice(PENDING_STORE.length + 1));
      if (parsed) owners.add(parsed.owner);
    }
  }
  let changed = false;
  try {
    changed = (await removePendingRecords(backend, expired, 'retention_end')) > 0;
    changed = (await removeQuarantinedRecords(backend, quarantineExpired, 'retention_end')) > 0 || changed;
  } catch {
    // Retried by the next check.
  }
  for (const owner of owners) await releasePendingKeyIfUnused(backend, owner);
  return changed;
}

/** Roster rules of ADR 3.10.4 that a timer can see: window closed, local session deadline. */
async function runRosterChecks(backend: OfflineStoreBackend, allowConfirm: boolean): Promise<void> {
  const now = offlineNow();
  const online = isOnline();
  const identity = isAccountContextBlocked() ? undefined : getCurrentAccountContext();
  const rosters = await listSafely<unknown>(backend, ROSTERS_STORE);
  const states = new Map(
    (await listSafely<OwnerState>(backend, OWNER_STATE_STORE)).map(({ key, value }) => [key, value]),
  );
  const expiredOwners = new Set<string>();
  const doomed = new Set<string>();
  for (const { key, value } of rosters) {
    const parsed = parseRosterKey(key);
    if (!parsed || !isRosterShape(value, parsed.owner, parsed.eventId)) {
      doomed.add(key);
      continue;
    }
    // Not the browser's active account any more (INV-17). Unknown identity: decided later.
    if (identity !== null && identity !== undefined && parsed.owner !== identity) {
      doomed.add(key);
      continue;
    }
    if (rosterWindowClosed(value.checkInClosesAt, value.syncClosesAt, now)) {
      doomed.add(key);
      continue;
    }
    const state = states.get(parsed.owner);
    if (!state || typeof state.rosterValidUntil !== 'number' || now >= state.rosterValidUntil) {
      expiredOwners.add(parsed.owner);
    }
  }
  for (const owner of expiredOwners) {
    const confirmSession = getOfflineSessionConfirmer();
    if (online && allowConfirm && confirmSession && owner === currentOwner()) {
      // A renewed session keeps its roster: the bootstrap reports the new expiry.
      try {
        await confirmSession();
      } catch {
        // Treated as not renewed.
      }
      const state = await backend.get<OwnerState>(OWNER_STATE_STORE, owner).catch(() => undefined);
      if (state && typeof state.rosterValidUntil === 'number' && offlineNow() < state.rosterValidUntil) continue;
    } else if (online) {
      // Online without a confirmation yet: kept until one runs (the store does not read it meanwhile).
      continue;
    }
    for (const { key } of rosters) {
      if (parseRosterKey(key)?.owner === owner) doomed.add(key);
    }
  }
  for (const roster of Array.from(memoryRosters.values())) {
    if (
      (identity !== null && identity !== undefined && roster.ownerPid !== identity) ||
      rosterWindowClosed(roster.checkInClosesAt, roster.syncClosesAt, now) ||
      now >= roster.rosterValidUntil
    ) {
      memoryRosters.delete(rosterKey(roster.ownerPid, roster.eventId));
      notify();
    }
  }
  if (doomed.size > 0) {
    const purged = await purgeRosterEntries(backend, (owner, eventId) =>
      eventId !== null && doomed.has(rosterKey(owner, eventId)),
    );
    if (purged > 0) notify();
  }
  // Stray roster keys and owner states (a crash between writes): gone with their last roster.
  await purgeRosterEntries(backend, () => false);
}

async function runMaintenance(backend: OfflineStoreBackend, allowConfirm: boolean): Promise<void> {
  if (!(await backend.exists().catch(() => false))) {
    await runRosterChecks(backend, false).catch(() => undefined);
    return;
  }
  // A page that starts offline uses the offset an earlier page learned (ADR 3.10.3).
  adoptPersistedServerClockOffset(await backend.get<number>(META_STORE, META_OFFSET_KEY).catch(() => undefined));
  // Session deadlines learned before the store loaded.
  for (const [owner, until] of knownRosterDeadlines()) await updateOwnerState(owner, until);
  const changed = await runRetention(backend);
  await runRosterChecks(backend, allowConfirm);
  if (changed) notify();
}

/** One maintenance pass now (retention, roster checks); `offlineBridge` runs it at start and every minute. */
export async function runOfflineStoreMaintenance(): Promise<void> {
  await ensureStoreOpened();
  await runMaintenance(getOfflineStoreBackend(), true).catch(() => undefined);
}

// ---------------------------------------------------------------------------------------------
// Rosters: consumer API (owner-scoped)
// ---------------------------------------------------------------------------------------------

/** Canonical lowercase hex SHA-256 matching backend `event_tickets::hash_ticket_code`. */
export async function sha256TicketCode(canonicalCode: string): Promise<string> {
  const digest = await subtle().digest('SHA-256', new TextEncoder().encode(canonicalCode));
  return Array.from(new Uint8Array(digest), (b) => b.toString(16).padStart(2, '0')).join('');
}

/** Saves the active owner's roster for `pack.event.id`. */
export async function saveOfflinePack(pack: CheckInPackResponse): Promise<OfflinePackSummary> {
  await ensureStoreOpened();
  const owner = requireOwner();
  const eventId = pack.event.id;
  if (!isEventId(eventId)) throw new Error('This check-in pack has an invalid event id.');
  const envelope: RosterEnvelope = { pack, downloadedAt: nowIso() };
  const rosterValidUntil = await resolveRosterValidUntil(owner);
  try {
    await writeRoster(getOfflineStoreBackend(), owner, envelope, rosterValidUntil);
    memoryRosters.delete(rosterKey(owner, eventId));
  } catch (err) {
    if (!isOfflineStorageUnavailableError(err)) throw err;
    memoryRosters.set(rosterKey(owner, eventId), {
      ownerPid: owner,
      eventId,
      envelope,
      checkInClosesAt: pack.event.check_in_closes_at,
      syncClosesAt: pack.event.sync_closes_at,
      rosterValidUntil,
    });
  }
  notify();
  // A roster downloads online and allows offline scans: load the guard's code while online.
  warmOfflineCheckInGuard();
  return summaryFor(eventId, envelope, await countOwnPending(eventId));
}

export async function loadOfflinePack(
  eventId: string,
): Promise<{ pack: CheckInPackResponse; summary: OfflinePackSummary } | null> {
  await ensureStoreOpened();
  const owner = currentOwner();
  if (!owner || !isEventId(eventId)) return null;
  const envelope = await readOwnRoster(owner, eventId);
  if (!envelope) return null;
  return { pack: envelope.pack, summary: summaryFor(eventId, envelope, await countOwnPending(eventId)) };
}

/** The roster summary, or a pending-only summary when the roster is gone. */
export async function getOfflinePackSummary(eventId: string): Promise<OfflinePackSummary | null> {
  const loaded = await loadOfflinePack(eventId);
  if (loaded) return loaded.summary;
  const pending = await getOwnPendingSummary(eventId);
  if (pending.count === 0) return null;
  return {
    eventId,
    downloadedAt: '',
    generatedAt: '',
    totalEntries: 0,
    pendingSyncCount: pending.count,
    syncClosesAt: pending.syncClosesAt ?? '',
  };
}

function foldSearchText(raw: string): string {
  return raw
    .replace(/đ/g, 'd')
    .replace(/Đ/g, 'D')
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .toLowerCase()
    .trim();
}

/**
 * Searches the active owner's roster by guest name (`>= 3` folded chars), returning at most 5
 * PII-minimized matches (`masked_email` + optional `affiliation` only).
 */
export async function searchOfflinePackGuests(eventId: string, query: string): Promise<OfflineMaskedGuestMatch[]> {
  const folded = foldSearchText(query);
  if (Array.from(folded).length < 3) return [];
  const loaded = await loadOfflinePack(eventId);
  if (!loaded) return [];
  const queuedTimes = new Map<string, string>();
  for (const item of await listOwnPending(eventId, { includeHidden: true })) {
    if (!queuedTimes.has(item.ticketCodeHash)) queuedTimes.set(item.ticketCodeHash, item.scannedAt);
  }
  const matches: OfflineMaskedGuestMatch[] = [];
  for (const entry of loaded.pack.entries) {
    if (!foldSearchText(entry.participant_name).includes(folded)) continue;
    matches.push({
      ticket_code_hash: entry.ticket_code_hash,
      participant_name: entry.participant_name,
      masked_email: entry.masked_email,
      affiliation: entry.affiliation ?? null,
      participation_type: entry.type,
      checked_in_at: entry.checked_in_at ?? queuedTimes.get(entry.ticket_code_hash) ?? null,
    });
    if (matches.length >= 5) break;
  }
  return matches;
}

// ---------------------------------------------------------------------------------------------
// Pending check-ins: consumer API (owner-scoped)
// ---------------------------------------------------------------------------------------------

let persistenceRequested = false;

/** Best effort: makes eviction under storage pressure less likely (MA-T13-23). */
function requestPersistentStorageOnce(): void {
  if (persistenceRequested) return;
  persistenceRequested = true;
  try {
    const storage = typeof navigator === 'undefined' ? undefined : navigator.storage;
    if (storage && typeof storage.persist === 'function') {
      void storage.persist().catch(() => false);
    }
  } catch {
    // Eviction stays a residual risk (ADR 8.2).
  }
}

/**
 * Writes one pending check-in for the active owner. Throws `OfflineStorageUnavailableError` when
 * IndexedDB cannot take it; nothing partial is stored (A15).
 */
export async function queuePendingCheckIn(input: QueuePendingCheckInInput): Promise<{ entryId: string }> {
  await ensureStoreOpened();
  const owner = requireOwner();
  const entryId = randomId();
  await writePendingRecord(owner, input, entryId);
  requestPersistentStorageOnce();
  notify();
  return { entryId };
}

/**
 * The legacy move (ADR 3.10.6) writes a v1 entry as the active owner's pending check-in, keeping
 * its entry id, so a second write of the same entry is a no-op.
 */
export async function queueLegacyPendingCheckIn(
  input: QueuePendingCheckInInput & { entryId: string },
): Promise<void> {
  await ensureStoreOpened();
  const owner = requireOwner();
  if (!ENTRY_ID_PATTERN.test(input.entryId)) throw new Error('This check-in cannot be stored offline.');
  await writePendingRecord(owner, input, input.entryId);
  requestPersistentStorageOnce();
  notify();
}

async function writePendingRecord(
  owner: string,
  input: QueuePendingCheckInInput,
  entryId: string,
): Promise<void> {
  if (!isEventId(input.eventId) || !isInstant(input.syncClosesAt)) {
    throw new Error('This check-in cannot be stored offline.');
  }
  const payload: PendingPayload = {
    ticket_id: input.ticketId,
    ticket_code_hash: input.ticketCodeHash,
    method: input.method,
    scanned_at: input.scannedAt,
  };
  if (!isPayloadShape(payload)) throw new Error('This check-in cannot be stored offline.');
  const backend = getOfflineStoreBackend();
  const storeKey = pendingKey(owner, input.eventId, entryId);
  try {
    for (let attempt = 0; attempt < 3; attempt += 1) {
      const key = await ensureOwnerKey(backend, 'pending', owner);
      const { iv, ciphertext } = await encrypt(
        key.key,
        pendingAad(owner, input.eventId, entryId, input.syncClosesAt),
        payload,
      );
      const record: StoredPending = {
        v: 2,
        ownerPid: owner,
        eventId: input.eventId,
        entryId,
        queuedAt: nowIso(),
        syncClosesAt: input.syncClosesAt,
        keyId: key.id,
        iv,
        ciphertext,
      };
      const offset = currentServerClockOffset();
      const written = await backend.transaction([KEYS_STORE, PENDING_STORE, META_STORE], async (tx) => {
        const current = await tx.get<StoredKey>(KEYS_STORE, keyName('pending', owner));
        // The key was released meanwhile (its owner had no record left): encrypt again.
        if (!isStoredKey(current) || current.id !== key.id) return false;
        // The entry id makes a second write a no-op.
        if ((await tx.get(PENDING_STORE, storeKey)) === undefined) {
          await tx.put(PENDING_STORE, storeKey, record);
        }
        if (offset !== null) await tx.put(META_STORE, META_OFFSET_KEY, offset);
        return true;
      });
      if (written) return;
    }
  } catch (err) {
    if (isOfflineStorageUnavailableError(err)) throw err;
    throw new OfflineStorageUnavailableError(undefined, { cause: err });
  }
  throw new OfflineStorageUnavailableError();
}

/**
 * The active owner's pending check-ins of one event, decrypted, in scan order. Records past
 * their local deadline are hidden unless `includeHidden` (A3). Unreadable records move to
 * quarantine.
 */
export async function listOwnPending(
  eventId: string,
  options?: { includeHidden?: boolean },
): Promise<OwnPendingCheckIn[]> {
  await ensureStoreOpened();
  const owner = currentOwner();
  if (!owner || !isEventId(eventId)) return [];
  const backend = getOfflineStoreBackend();
  const entries = await listSafely<unknown>(backend, PENDING_STORE, `${owner}:${eventId}:`);
  if (entries.length === 0) return [];
  let key: StoredKey | null;
  try {
    key = await readOwnerKey(backend, 'pending', owner);
  } catch {
    // A failed read is not a missing key: nothing is quarantined, the next read tries again.
    return [];
  }
  const now = offlineNow();
  const out: OwnPendingCheckIn[] = [];
  for (const { key: storeKey, value } of entries) {
    const parsed = parsePendingKey(storeKey);
    if (!parsed || !isPendingShape(value, parsed)) {
      await quarantinePendingRecord(backend, storeKey, 'shape');
      continue;
    }
    if (!key || key.id !== value.keyId) {
      await quarantinePendingRecord(backend, storeKey, 'key_missing');
      continue;
    }
    const payload = await decrypt<unknown>(
      key.key,
      pendingAad(owner, eventId, value.entryId, value.syncClosesAt),
      value.iv,
      value.ciphertext,
    );
    if (!isPayloadShape(payload)) {
      await quarantinePendingRecord(backend, storeKey, 'aad');
      continue;
    }
    if (!options?.includeHidden && now >= Date.parse(value.syncClosesAt)) continue;
    out.push({
      entryId: value.entryId,
      eventId,
      queuedAt: value.queuedAt,
      syncClosesAt: value.syncClosesAt,
      ticketId: payload.ticket_id,
      ticketCodeHash: payload.ticket_code_hash,
      method: payload.method,
      scannedAt: payload.scanned_at,
    });
  }
  return out.sort(
    (a, b) => Date.parse(a.scannedAt) - Date.parse(b.scannedAt) || (a.entryId < b.entryId ? -1 : 1),
  );
}

/** Entry ids of the active owner's pending check-ins of one event (plaintext keys only). */
export async function listOwnPendingEntryIds(eventId: string): Promise<string[]> {
  await ensureStoreOpened();
  const owner = currentOwner();
  if (!owner || !isEventId(eventId)) return [];
  const entries = await listSafely<unknown>(getOfflineStoreBackend(), PENDING_STORE, `${owner}:${eventId}:`);
  return entries.flatMap(({ key }) => {
    const parsed = parsePendingKey(key);
    return parsed ? [parsed.entryId] : [];
  });
}

/** Counts the active owner's pending check-ins (of one event, or all); never another account's. */
export async function countOwnPending(eventId?: string): Promise<number> {
  return (await getOwnPendingSummary(eventId)).count;
}

/** The active owner's pending check-ins per event with their deadlines (plaintext metadata). */
export async function getOwnPendingSummary(eventId?: string): Promise<OwnPendingSummary> {
  await ensureStoreOpened();
  const owner = currentOwner();
  const empty: OwnPendingSummary = { count: 0, syncClosesAt: null, events: [] };
  if (!owner || (eventId !== undefined && !isEventId(eventId))) return empty;
  const prefix = eventId ? `${owner}:${eventId}:` : `${owner}:`;
  const entries = await listSafely<unknown>(getOfflineStoreBackend(), PENDING_STORE, prefix);
  const byEvent = new Map<string, OwnPendingEventSummary>();
  for (const { key, value } of entries) {
    const parsed = parsePendingKey(key);
    if (!parsed) continue;
    const deadline = isObject(value) && isInstant(value.syncClosesAt) ? value.syncClosesAt : null;
    const summary = byEvent.get(parsed.eventId) ?? { eventId: parsed.eventId, count: 0, syncClosesAt: null };
    summary.count += 1;
    if (deadline && (!summary.syncClosesAt || Date.parse(deadline) < Date.parse(summary.syncClosesAt))) {
      summary.syncClosesAt = deadline;
    }
    byEvent.set(parsed.eventId, summary);
  }
  const events = Array.from(byEvent.values());
  const deadlines = events.flatMap((event) => (event.syncClosesAt ? [event.syncClosesAt] : []));
  return {
    count: events.reduce((total, event) => total + event.count, 0),
    syncClosesAt: deadlines.length > 0
      ? deadlines.reduce((earliest, next) => (Date.parse(next) < Date.parse(earliest) ? next : earliest))
      : null,
    events,
  };
}

/** The active owner's quarantined check-ins: counts only, never their content (A13). */
export async function listOwnQuarantined(eventId?: string): Promise<OwnQuarantineSummary> {
  await ensureStoreOpened();
  const owner = currentOwner();
  if (!owner) return { count: 0, events: [] };
  const entries = await listSafely<QuarantineEntry>(
    getOfflineStoreBackend(),
    QUARANTINE_STORE,
    `${PENDING_STORE}:${owner}:`,
  );
  const byEvent = new Map<string, number>();
  for (const { value } of entries) {
    if (!isObject(value) || value.ownerPid !== owner || !value.eventId) continue;
    if (eventId !== undefined && value.eventId !== eventId) continue;
    byEvent.set(value.eventId, (byEvent.get(value.eventId) ?? 0) + 1);
  }
  const events = Array.from(byEvent.entries()).map(([id, count]) => ({ eventId: id, count }));
  return { count: events.reduce((total, event) => total + event.count, 0), events };
}

/**
 * Exit 1: the server answered these entries (results map to entries by position). Only answered
 * entries leave; the owner's roster learns the checked-in times.
 */
export async function applySyncResults(
  eventId: string,
  sentEntryIds: readonly string[],
  report: SyncCheckInsResponse,
): Promise<OfflinePackSummary | null> {
  const owner = currentOwner();
  if (!owner || !isEventId(eventId)) return null;
  const backend = getOfflineStoreBackend();
  const answered = Math.min(sentEntryIds.length, report.results.length);
  const records = new Map(
    (await listOwnPending(eventId, { includeHidden: true })).map((record) => [record.entryId, record]),
  );
  const keys: string[] = [];
  const checkedInByHash = new Map<string, string>();
  for (let index = 0; index < answered; index += 1) {
    const entryId = sentEntryIds[index];
    const result = report.results[index];
    if (!result || !ENTRY_ID_PATTERN.test(entryId)) continue;
    keys.push(pendingKey(owner, eventId, entryId));
    const record = records.get(entryId);
    const checkedInAt = result.receipt?.check_in.checked_in_at;
    if (record && checkedInAt) checkedInByHash.set(record.ticketCodeHash, checkedInAt);
  }
  await removePendingRecords(backend, keys, 'sync_result');
  await releasePendingKeyIfUnused(backend, owner);
  const envelope = await readOwnRoster(owner, eventId);
  let summaryEnvelope = envelope;
  if (envelope && checkedInByHash.size > 0) {
    const nextPack: CheckInPackResponse = {
      ...envelope.pack,
      entries: envelope.pack.entries.map((entry) => {
        const checkedInAt = checkedInByHash.get(entry.ticket_code_hash);
        return checkedInAt && !entry.checked_in_at ? { ...entry, checked_in_at: checkedInAt } : entry;
      }),
    };
    summaryEnvelope = { ...envelope, pack: nextPack };
    try {
      const state = await backend.get<OwnerState>(OWNER_STATE_STORE, owner);
      if (memoryRosters.has(rosterKey(owner, eventId))) {
        const inMemory = memoryRosters.get(rosterKey(owner, eventId))!;
        inMemory.envelope = summaryEnvelope;
      } else if (state) {
        await writeRoster(backend, owner, summaryEnvelope, state.rosterValidUntil);
      }
    } catch {
      // The roster keeps its earlier times; the server holds the truth.
    }
  }
  notify();
  return summaryEnvelope ? summaryFor(eventId, summaryEnvelope, await countOwnPending(eventId)) : null;
}

/** Exit 2: the owner's deliberate discard, called only after the audit endpoint answered 204. */
export async function discardOwnPending(eventId: string, entryIds: readonly string[]): Promise<number> {
  const owner = currentOwner();
  if (!owner || !isEventId(eventId)) return 0;
  const backend = getOfflineStoreBackend();
  const keys = entryIds.filter((id) => ENTRY_ID_PATTERN.test(id)).map((id) => pendingKey(owner, eventId, id));
  const removed = await removePendingRecords(backend, keys, 'owner_discard');
  await releasePendingKeyIfUnused(backend, owner);
  notify();
  return removed;
}

/**
 * Exit 3, early: `POST /api/v1/admin/events/{id}/check-ins/sync` answered
 * `check_in_window_closed`, so the server can never accept this event's records (A1). Retention
 * is owner-agnostic: every pending and quarantined record of the event goes.
 */
export async function endRetentionForEvent(eventId: string): Promise<number> {
  if (!isEventId(eventId)) return 0;
  const backend = getOfflineStoreBackend();
  const owners = new Set<string>();
  const pending = (await listSafely<unknown>(backend, PENDING_STORE)).filter(({ key }) => {
    const parsed = parsePendingKey(key);
    if (parsed?.eventId === eventId) owners.add(parsed.owner);
    return parsed?.eventId === eventId;
  });
  const quarantined = (await listSafely<QuarantineEntry>(backend, QUARANTINE_STORE)).filter(
    ({ value }) => isObject(value) && value.eventId === eventId,
  );
  let removed = 0;
  try {
    removed += await removePendingRecords(backend, pending.map(({ key }) => key), 'retention_end');
    removed += await removeQuarantinedRecords(backend, quarantined.map(({ key }) => key), 'retention_end');
  } catch {
    // Retried at the next sync answer or deadline.
  }
  for (const owner of owners) await releasePendingKeyIfUnused(backend, owner);
  if (removed > 0) notify();
  return removed;
}

/** Events of the active owner's (and unattributable) quarantined records without a server deadline. */
export async function listQuarantineEventsAwaitingDeadline(): Promise<string[]> {
  const owner = currentOwner();
  const entries = await listSafely<QuarantineEntry>(getOfflineStoreBackend(), QUARANTINE_STORE);
  const events = new Set<string>();
  for (const { value } of entries) {
    if (!isObject(value) || !isEventId(value.eventId) || value.eventDeadline) continue;
    if (value.ownerPid !== null && value.ownerPid !== owner) continue;
    events.add(value.eventId);
  }
  return Array.from(events);
}

/** Records the event's server deadline (`ends_at` + 24 h) for its quarantined records, or `gone`. */
export async function setQuarantineEventDeadline(eventId: string, deadline: string | 'gone'): Promise<void> {
  if (!isEventId(eventId) || (deadline !== 'gone' && !isInstant(deadline))) return;
  const backend = getOfflineStoreBackend();
  const entries = (await listSafely<QuarantineEntry>(backend, QUARANTINE_STORE)).filter(
    ({ value }) => isObject(value) && value.eventId === eventId && !value.eventDeadline,
  );
  if (entries.length === 0) return;
  try {
    await backend.transaction([QUARANTINE_STORE], async (tx) => {
      for (const { key } of entries) {
        const current = await tx.get<QuarantineEntry>(QUARANTINE_STORE, key);
        if (!isObject(current)) continue;
        await tx.put(QUARANTINE_STORE, key, { ...current, eventDeadline: deadline } satisfies QuarantineEntry);
      }
    });
  } catch {
    // Fetched again later.
  }
}

// ---------------------------------------------------------------------------------------------
// Offline verification at the gate
// ---------------------------------------------------------------------------------------------

function normalizeCredentialCode(credential: CheckInCredential): string | null {
  if (credential.method === 'qr') {
    const raw = credential.qr_payload.trim();
    if (!isValidTicketQrPayload(raw)) return null;
    return raw.slice(4);
  }
  return normalizeTicketIdInput(credential.ticket_id);
}

/**
 * Verifies a credential against the active owner's roster (`API-134`), returns a receipt in the
 * online format, and queues one minimized pending check-in for sync.
 */
export async function verifyOfflineCredential(
  eventId: string,
  credential: CheckInCredential,
  actor: { id: string; name: string },
  nowMs = offlineNow(),
): Promise<OfflineVerificationResult> {
  const canonicalCode = normalizeCredentialCode(credential);
  if (!canonicalCode) {
    return {
      kind: 'error',
      code: credential.method === 'qr' ? 'invalid_qr_payload' : 'invalid_ticket_id',
      message:
        credential.method === 'qr'
          ? 'The QR code is invalid.'
          : 'Enter a valid 20-character hexadecimal ticket code using 0–9 and A–F.',
    };
  }
  if (!currentOwner()) {
    return {
      kind: 'error',
      code: 'offline_identity_unknown',
      message: new OfflineOwnerUnknownError().message,
    };
  }

  const loaded = await loadOfflinePack(eventId);
  if (!loaded) {
    return {
      kind: 'error',
      code: 'offline_pack_missing',
      message:
        'You are offline and no check-in pack is cached for this event. Reconnect and download the check-in pack first.',
    };
  }
  const { pack } = loaded;

  const opensMs = Date.parse(pack.event.check_in_opens_at);
  const closesMs = Date.parse(pack.event.check_in_closes_at);
  if (Number.isFinite(opensMs) && nowMs < opensMs) {
    return { kind: 'error', code: 'not_open', message: 'Check-in opens two hours before the event starts.' };
  }
  if (Number.isFinite(closesMs) && nowMs >= closesMs) {
    return { kind: 'error', code: 'ended', message: 'The event end time has passed, so check-in is closed.' };
  }

  const hash = await sha256TicketCode(canonicalCode);
  const entry: CheckInPackEntryView | undefined = pack.entries.find((item) => item.ticket_code_hash === hash);
  if (!entry) {
    return { kind: 'error', code: 'ticket_not_found', message: 'No valid ticket was found in the cached check-in pack.' };
  }

  const existingLocal = (await listOwnPending(eventId, { includeHidden: true })).find(
    (item) => item.ticketCodeHash === hash,
  );
  const alreadyCheckedInAt = entry.checked_in_at ?? existingLocal?.scannedAt ?? null;
  const scannedAtIso = new Date(nowMs).toISOString();
  const offlineActor = { id: actor.id, name: `${actor.name} (offline queue)` };

  if (alreadyCheckedInAt) {
    return {
      kind: 'verified',
      queued: { entryId: existingLocal?.entryId ?? null },
      response: {
        result: 'already_checked_in',
        ticket_id: formatTicketId(canonicalCode),
        participant: { name: entry.participant_name, type: entry.type },
        check_in: {
          id: existingLocal?.entryId ?? `offline-existing-${hash}`,
          method: credential.method,
          checked_in_at: alreadyCheckedInAt,
          checked_in_by: offlineActor,
        },
      },
    };
  }

  let queued: { entryId: string };
  try {
    queued = await queuePendingCheckIn({
      eventId,
      ticketId: credential.method === 'qr' ? `EH1:${canonicalCode}` : canonicalCode,
      ticketCodeHash: hash,
      method: credential.method,
      scannedAt: scannedAtIso,
      syncClosesAt: pack.event.sync_closes_at,
    });
  } catch (err) {
    if (err instanceof OfflineOwnerUnknownError) {
      return { kind: 'error', code: 'offline_identity_unknown', message: err.message };
    }
    // There is no in-memory fallback for pending check-ins (A15).
    return { kind: 'error', code: 'offline_storage_unavailable', message: OFFLINE_STORAGE_UNAVAILABLE_MESSAGE };
  }

  return {
    kind: 'verified',
    queued: { entryId: queued.entryId },
    response: {
      result: 'checked_in',
      ticket_id: formatTicketId(canonicalCode),
      participant: { name: entry.participant_name, type: entry.type },
      check_in: {
        id: `offline-${queued.entryId}`,
        method: credential.method,
        checked_in_at: scannedAtIso,
        checked_in_by: offlineActor,
      },
    },
  };
}

/** The active owner, as the store sees it (`null` when nothing may be read). */
export function getOfflineOwner(): string | null {
  return currentOwner();
}

/**
 * Test helper: a new page instance of this module (rosters kept in page memory, flags). Stored
 * data is reset through the injected backend; pending check-ins never live in memory, so this
 * touches none.
 */
export function resetOfflineCheckInStoreForTests(): void {
  memoryRosters.clear();
  persistenceRequested = false;
}
