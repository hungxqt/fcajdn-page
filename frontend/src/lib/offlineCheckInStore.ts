import { registerSessionEndHandler } from './requestIdentity';
import { formatTicketId, isValidTicketQrPayload, normalizeTicketIdInput } from './tickets';
import type {
  CheckInCredential,
  CheckInPackEntryView,
  CheckInPackResponse,
  CheckInResponse,
  SyncCheckInEntryInput,
  SyncCheckInsResponse,
  ViewerParticipationType,
} from '../types/api';

const DB_NAME = 'eventhub-offline-check-in';
const DB_VERSION = 1;
const KEY_STORE = 'keys';
const PACK_STORE = 'packs';
const OUTBOX_STORE = 'outbox';
const PRIMARY_KEY_ID = 'aes-gcm-primary';

interface EncryptedPayloadRecord {
  iv: Uint8Array;
  ciphertext: ArrayBuffer;
  updatedAt: string;
}

interface StoredPackEnvelope {
  pack: CheckInPackResponse;
  downloadedAt: string;
}

export interface QueuedOfflineCheckIn extends SyncCheckInEntryInput {
  id: string;
  event_id: string;
  ticket_code_hash: string;
  participant_name: string;
  participant_type: ViewerParticipationType;
}

export interface OfflinePackSummary {
  eventId: string;
  downloadedAt: string;
  generatedAt: string;
  totalEntries: number;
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
  | { kind: 'verified'; response: CheckInResponse; queued: QueuedOfflineCheckIn }
  | { kind: 'error'; code: string; message: string };

// In-memory fallback used only when IndexedDB is unavailable in restricted environments/tests.
let memKey: CryptoKey | null = null;
const memPacks = new Map<string, EncryptedPayloadRecord>();
const memOutbox = new Map<string, QueuedOfflineCheckIn[]>();
// Outbox arrays are encrypted as a whole blob per event inside IndexedDB.
const memEncryptedOutbox = new Map<string, EncryptedPayloadRecord>();

function hasIndexedDb(): boolean {
  return typeof indexedDB !== 'undefined';
}

function getSubtleCrypto(): SubtleCrypto {
  const subtle = globalThis.crypto?.subtle;
  if (!subtle) {
    throw new Error('Offline encryption requires Web Crypto API support in a secure context.');
  }
  return subtle;
}

function openDb(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const req = indexedDB.open(DB_NAME, DB_VERSION);
    req.onupgradeneeded = () => {
      const db = req.result;
      if (!db.objectStoreNames.contains(KEY_STORE)) {
        db.createObjectStore(KEY_STORE);
      }
      if (!db.objectStoreNames.contains(PACK_STORE)) {
        db.createObjectStore(PACK_STORE);
      }
      if (!db.objectStoreNames.contains(OUTBOX_STORE)) {
        db.createObjectStore(OUTBOX_STORE);
      }
    };
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error ?? new Error('Failed to open offline IndexedDB store.'));
  });
}

async function idbGet<T>(storeName: string, key: string): Promise<T | undefined> {
  const db = await openDb();
  try {
    return await new Promise<T | undefined>((resolve, reject) => {
      const tx = db.transaction(storeName, 'readonly');
      const req = tx.objectStore(storeName).get(key);
      req.onsuccess = () => resolve(req.result as T | undefined);
      req.onerror = () => reject(req.error ?? new Error(`IndexedDB read error (${storeName})`));
    });
  } finally {
    db.close();
  }
}

async function idbPut<T>(storeName: string, key: string, value: T): Promise<void> {
  const db = await openDb();
  try {
    await new Promise<void>((resolve, reject) => {
      const tx = db.transaction(storeName, 'readwrite');
      tx.objectStore(storeName).put(value, key);
      tx.oncomplete = () => resolve();
      tx.onerror = () => reject(tx.error ?? new Error(`IndexedDB write error (${storeName})`));
      tx.onabort = () => reject(tx.error ?? new Error(`IndexedDB write aborted (${storeName})`));
    });
  } finally {
    db.close();
  }
}

async function idbDelete(storeName: string, key: string): Promise<void> {
  const db = await openDb();
  try {
    await new Promise<void>((resolve, reject) => {
      const tx = db.transaction(storeName, 'readwrite');
      tx.objectStore(storeName).delete(key);
      tx.oncomplete = () => resolve();
      tx.onerror = () => reject(tx.error ?? new Error(`IndexedDB delete error (${storeName})`));
    });
  } finally {
    db.close();
  }
}

async function idbClearAllStores(): Promise<void> {
  const db = await openDb();
  try {
    await new Promise<void>((resolve, reject) => {
      const tx = db.transaction([KEY_STORE, PACK_STORE, OUTBOX_STORE], 'readwrite');
      tx.objectStore(KEY_STORE).clear();
      tx.objectStore(PACK_STORE).clear();
      tx.objectStore(OUTBOX_STORE).clear();
      tx.oncomplete = () => resolve();
      tx.onerror = () => reject(tx.error ?? new Error('Failed to wipe offline stores.'));
    });
  } finally {
    db.close();
  }
}

async function getOrCreateAesKey(): Promise<CryptoKey> {
  if (hasIndexedDb()) {
    const existing = await idbGet<CryptoKey>(KEY_STORE, PRIMARY_KEY_ID);
    if (existing) return existing;
    const generated = await getSubtleCrypto().generateKey(
      { name: 'AES-GCM', length: 256 },
      false,
      ['encrypt', 'decrypt'],
    );
    await idbPut(KEY_STORE, PRIMARY_KEY_ID, generated);
    return generated;
  }

  if (!memKey) {
    memKey = await getSubtleCrypto().generateKey(
      { name: 'AES-GCM', length: 256 },
      false,
      ['encrypt', 'decrypt'],
    );
  }
  return memKey;
}

async function getExistingAesKey(): Promise<CryptoKey | null> {
  if (hasIndexedDb()) {
    return (await idbGet<CryptoKey>(KEY_STORE, PRIMARY_KEY_ID)) ?? null;
  }
  return memKey;
}

async function encryptJson(value: unknown): Promise<EncryptedPayloadRecord> {
  const key = await getOrCreateAesKey();
  const iv = globalThis.crypto.getRandomValues(new Uint8Array(12));
  const plaintext = new TextEncoder().encode(JSON.stringify(value));
  const ciphertext = await getSubtleCrypto().encrypt({ name: 'AES-GCM', iv }, key, plaintext);
  return {
    iv,
    ciphertext,
    updatedAt: new Date().toISOString(),
  };
}

async function decryptJson<T>(record: EncryptedPayloadRecord): Promise<T | null> {
  const key = await getExistingAesKey();
  if (!key) return null;
  try {
    const ivCopy = new Uint8Array(record.iv);
    const decrypted = await getSubtleCrypto().decrypt(
      { name: 'AES-GCM', iv: ivCopy },
      key,
      record.ciphertext,
    );
    return JSON.parse(new TextDecoder().decode(decrypted)) as T;
  } catch {
    return null;
  }
}

function normalizeCredentialCode(credential: CheckInCredential): string | null {
  if (credential.method === 'qr') {
    const raw = credential.qr_payload.trim();
    if (!isValidTicketQrPayload(raw)) return null;
    return raw.slice(4);
  }
  return normalizeTicketIdInput(credential.ticket_id);
}

/** Canonical lowercase hex SHA-256 matching backend `event_tickets::hash_ticket_code`. */
export async function sha256TicketCode(canonicalCode: string): Promise<string> {
  const digest = await getSubtleCrypto().digest(
    'SHA-256',
    new TextEncoder().encode(canonicalCode),
  );
  return Array.from(new Uint8Array(digest), (b) => b.toString(16).padStart(2, '0')).join('');
}

async function readStoredPack(eventId: string, nowMs = Date.now()): Promise<StoredPackEnvelope | null> {
  const record = hasIndexedDb()
    ? await idbGet<EncryptedPayloadRecord>(PACK_STORE, eventId)
    : memPacks.get(eventId);
  if (!record) return null;
  const decoded = await decryptJson<StoredPackEnvelope>(record);
  if (!decoded) {
    await deleteOfflinePack(eventId);
    return null;
  }
  const syncClosesMs = Date.parse(decoded.pack.event.sync_closes_at);
  if (Number.isFinite(syncClosesMs) && nowMs >= syncClosesMs) {
    await deleteOfflinePack(eventId);
    return null;
  }
  return decoded;
}

async function writeStoredPack(eventId: string, envelope: StoredPackEnvelope): Promise<void> {
  const record = await encryptJson(envelope);
  if (hasIndexedDb()) {
    await idbPut(PACK_STORE, eventId, record);
  } else {
    memPacks.set(eventId, record);
  }
}

export async function saveOfflinePack(pack: CheckInPackResponse): Promise<OfflinePackSummary> {
  const envelope: StoredPackEnvelope = {
    pack,
    downloadedAt: new Date().toISOString(),
  };
  await writeStoredPack(pack.event.id, envelope);
  const outbox = await loadOfflineOutbox(pack.event.id);
  return {
    eventId: pack.event.id,
    downloadedAt: envelope.downloadedAt,
    generatedAt: pack.generated_at,
    totalEntries: pack.entries.length,
    pendingSyncCount: outbox.length,
    syncClosesAt: pack.event.sync_closes_at,
  };
}

export async function loadOfflinePack(
  eventId: string,
  nowMs = Date.now(),
): Promise<{ pack: CheckInPackResponse; summary: OfflinePackSummary } | null> {
  const envelope = await readStoredPack(eventId, nowMs);
  if (!envelope) return null;
  const outbox = await loadOfflineOutbox(eventId);
  return {
    pack: envelope.pack,
    summary: {
      eventId: envelope.pack.event.id,
      downloadedAt: envelope.downloadedAt,
      generatedAt: envelope.pack.generated_at,
      totalEntries: envelope.pack.entries.length,
      pendingSyncCount: outbox.length,
      syncClosesAt: envelope.pack.event.sync_closes_at,
    },
  };
}

export async function deleteOfflinePack(eventId: string): Promise<void> {
  if (hasIndexedDb()) {
    await idbDelete(PACK_STORE, eventId);
  } else {
    memPacks.delete(eventId);
  }
}

export async function loadOfflineOutbox(eventId: string): Promise<QueuedOfflineCheckIn[]> {
  const record = hasIndexedDb()
    ? await idbGet<EncryptedPayloadRecord>(OUTBOX_STORE, eventId)
    : memEncryptedOutbox.get(eventId);
  if (!record) return memOutbox.get(eventId) ?? [];
  const items = await decryptJson<QueuedOfflineCheckIn[]>(record);
  if (!items) {
    if (hasIndexedDb()) {
      await idbDelete(OUTBOX_STORE, eventId);
    } else {
      memEncryptedOutbox.delete(eventId);
    }
    return [];
  }
  return items;
}

async function saveOfflineOutbox(eventId: string, items: QueuedOfflineCheckIn[]): Promise<void> {
  if (items.length === 0) {
    if (hasIndexedDb()) {
      await idbDelete(OUTBOX_STORE, eventId);
    } else {
      memEncryptedOutbox.delete(eventId);
      memOutbox.delete(eventId);
    }
    return;
  }
  const record = await encryptJson(items);
  if (hasIndexedDb()) {
    await idbPut(OUTBOX_STORE, eventId, record);
  } else {
    memEncryptedOutbox.set(eventId, record);
    memOutbox.set(eventId, items);
  }
}

/**
 * Verifies a credential offline against the decrypted cached pack (`API-134`), returns an
 * optimistic gate receipt matching online UI format, and queues the scan encrypted for sync.
 */
export async function verifyOfflineCredential(
  eventId: string,
  credential: CheckInCredential,
  actor: { id: string; name: string },
  nowMs = Date.now(),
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

  const envelope = await readStoredPack(eventId, nowMs);
  if (!envelope) {
    return {
      kind: 'error',
      code: 'offline_pack_missing',
      message:
        'You are offline and no check-in pack is cached for this event. Reconnect and download the check-in pack first.',
    };
  }

  const opensMs = Date.parse(envelope.pack.event.check_in_opens_at);
  const closesMs = Date.parse(envelope.pack.event.check_in_closes_at);
  if (Number.isFinite(opensMs) && nowMs < opensMs) {
    return {
      kind: 'error',
      code: 'not_open',
      message: 'Check-in opens two hours before the event starts.',
    };
  }
  if (Number.isFinite(closesMs) && nowMs >= closesMs) {
    return {
      kind: 'error',
      code: 'ended',
      message: 'The event end time has passed, so check-in is closed.',
    };
  }

  const hash = await sha256TicketCode(canonicalCode);
  const entry: CheckInPackEntryView | undefined = envelope.pack.entries.find(
    (item) => item.ticket_code_hash === hash,
  );
  if (!entry) {
    return {
      kind: 'error',
      code: 'ticket_not_found',
      message: 'No valid ticket was found in the cached check-in pack.',
    };
  }

  const outbox = await loadOfflineOutbox(eventId);
  const existingLocal = outbox.find((item) => item.ticket_code_hash === hash);
  const alreadyCheckedInAt = entry.checked_in_at ?? existingLocal?.scanned_at ?? null;
  const scannedAtIso = new Date(nowMs).toISOString();

  if (alreadyCheckedInAt) {
    const id = existingLocal?.id ?? `offline-existing-${hash}`;
    return {
      kind: 'verified',
      queued: existingLocal ?? {
        id,
        event_id: eventId,
        ticket_id: credential.method === 'qr' ? `EH1:${canonicalCode}` : canonicalCode,
        method: credential.method,
        scanned_at: scannedAtIso,
        ticket_code_hash: hash,
        participant_name: entry.participant_name,
        participant_type: entry.type,
      },
      response: {
        result: 'already_checked_in',
        ticket_id: formatTicketId(canonicalCode),
        participant: {
          name: entry.participant_name,
          type: entry.type,
        },
        check_in: {
          id,
          method: credential.method,
          checked_in_at: alreadyCheckedInAt,
          checked_in_by: {
            id: actor.id,
            name: `${actor.name} (offline queue)`,
          },
        },
      },
    };
  }

  const queuedId =
    typeof globalThis.crypto?.randomUUID === 'function'
      ? `offline-${globalThis.crypto.randomUUID()}`
      : `offline-${hash}-${nowMs}`;
  const queued: QueuedOfflineCheckIn = {
    id: queuedId,
    event_id: eventId,
    ticket_id: credential.method === 'qr' ? `EH1:${canonicalCode}` : canonicalCode,
    method: credential.method,
    scanned_at: scannedAtIso,
    ticket_code_hash: hash,
    participant_name: entry.participant_name,
    participant_type: entry.type,
  };

  await saveOfflineOutbox(eventId, [...outbox, queued]);

  return {
    kind: 'verified',
    queued,
    response: {
      result: 'checked_in',
      ticket_id: formatTicketId(canonicalCode),
      participant: {
        name: entry.participant_name,
        type: entry.type,
      },
      check_in: {
        id: queued.id,
        method: credential.method,
        checked_in_at: scannedAtIso,
        checked_in_by: {
          id: actor.id,
          name: `${actor.name} (offline queue)`,
        },
      },
    },
  };
}

/**
 * Reconciles a completed `POST /check-ins/sync` response against the encrypted outbox and pack:
 * clears synced/conflicting entries from the queue and updates cached check-in timestamps.
 */
export async function applyOfflineSyncOutcome(
  eventId: string,
  sentCount: number,
  syncResponse: SyncCheckInsResponse,
): Promise<OfflinePackSummary | null> {
  const outbox = await loadOfflineOutbox(eventId);
  const remaining = outbox.slice(sentCount);
  await saveOfflineOutbox(eventId, remaining);

  const envelope = await readStoredPack(eventId);
  if (!envelope) return null;

  const updatedByHash = new Map<string, string>();
  for (let i = 0; i < syncResponse.results.length; i += 1) {
    const item = syncResponse.results[i];
    const source = outbox[i];
    if (source && item?.receipt?.check_in.checked_in_at) {
      updatedByHash.set(source.ticket_code_hash, item.receipt.check_in.checked_in_at);
    }
  }
  if (updatedByHash.size > 0) {
    const nextPack: CheckInPackResponse = {
      ...envelope.pack,
      entries: envelope.pack.entries.map((entry) => {
        const syncedAt = updatedByHash.get(entry.ticket_code_hash);
        return syncedAt && !entry.checked_in_at
          ? { ...entry, checked_in_at: syncedAt }
          : entry;
      }),
    };
    await writeStoredPack(eventId, { ...envelope, pack: nextPack });
    return {
      eventId: nextPack.event.id,
      downloadedAt: envelope.downloadedAt,
      generatedAt: nextPack.generated_at,
      totalEntries: nextPack.entries.length,
      pendingSyncCount: remaining.length,
      syncClosesAt: nextPack.event.sync_closes_at,
    };
  }

  return {
    eventId: envelope.pack.event.id,
    downloadedAt: envelope.downloadedAt,
    generatedAt: envelope.pack.generated_at,
    totalEntries: envelope.pack.entries.length,
    pendingSyncCount: remaining.length,
    syncClosesAt: envelope.pack.event.sync_closes_at,
  };
}

export async function getOfflinePackSummary(eventId: string): Promise<OfflinePackSummary | null> {
  const [envelope, outbox] = await Promise.all([
    readStoredPack(eventId),
    loadOfflineOutbox(eventId),
  ]);
  if (!envelope && outbox.length === 0) {
    return null;
  }
  return {
    eventId,
    downloadedAt: envelope?.downloadedAt ?? '',
    generatedAt: envelope?.pack.generated_at ?? '',
    totalEntries: envelope?.pack.entries.length ?? 0,
    pendingSyncCount: outbox.length,
    syncClosesAt: envelope?.pack.event.sync_closes_at ?? '',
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
 * Search the AES-GCM encrypted offline verification pack by guest name (`>= 3` folded chars),
 * returning at most 5 PII-minimized matches (`masked_email` + optional `affiliation` only).
 */
export async function searchOfflinePackGuests(
  eventId: string,
  query: string,
  nowMs = Date.now(),
): Promise<OfflineMaskedGuestMatch[]> {
  const folded = foldSearchText(query);
  if (Array.from(folded).length < 3) {
    return [];
  }
  const [loaded, outbox] = await Promise.all([
    loadOfflinePack(eventId, nowMs),
    loadOfflineOutbox(eventId),
  ]);
  if (!loaded) {
    return [];
  }
  const queuedTimes = new Map<string, string>();
  for (const item of outbox) {
    if (!queuedTimes.has(item.ticket_code_hash)) {
      queuedTimes.set(item.ticket_code_hash, item.scanned_at);
    }
  }

  const matches: OfflineMaskedGuestMatch[] = [];
  for (const entry of loaded.pack.entries) {
    if (!foldSearchText(entry.participant_name).includes(folded)) {
      continue;
    }
    matches.push({
      ticket_code_hash: entry.ticket_code_hash,
      participant_name: entry.participant_name,
      masked_email: entry.masked_email,
      affiliation: entry.affiliation ?? null,
      participation_type: entry.type,
      checked_in_at: entry.checked_in_at ?? queuedTimes.get(entry.ticket_code_hash) ?? null,
    });
    if (matches.length >= 5) {
      break;
    }
  }
  return matches;
}

/** Wipe cached verification pack and queued outbox entries for a single event. */
export async function clearEventOfflinePack(eventId: string): Promise<void> {
  await deleteOfflinePack(eventId);
  await saveOfflineOutbox(eventId, []);
}

export async function clearOfflineCheckInState(): Promise<void> {
  memKey = null;
  memPacks.clear();
  memOutbox.clear();
  memEncryptedOutbox.clear();
  if (hasIndexedDb()) {
    try {
      await idbClearAllStores();
    } catch {
      // Ignore IndexedDB cleanup errors during logout teardown.
    }
  }
}

// D12 (PLAN.md): until the v2 store replaces it, a session end still wipes this v1 cache.
registerSessionEndHandler(() => clearOfflineCheckInState());
