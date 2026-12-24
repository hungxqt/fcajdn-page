/**
 * One-time move of v1 offline data (ADR-multi-account 3.10.6): each v1 entry is attributed once,
 * under the identity a fresh bootstrap shows, and never re-attributed.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { countOwnPending, listOwnPending, loadOfflinePack } from '../offlineCheckInStore';
import {
  runLegacyMove,
  runLegacyMoveWithFreshBootstrap,
  setLegacyOfflineBackendForTests,
} from '../offlineLegacyMove';
import {
  createMemoryOfflineStoreBackend,
  type MemoryOfflineStoreData,
  type OfflineStoreBackend,
} from '../offlineStoreBackend';
import {
  actAs,
  actAsGuest,
  EVENT_E,
  installOfflineServer,
  installOfflineTestEnvironment,
  makePack,
  makeTestUser,
  OWNER_A,
  OWNER_B,
  pendingRecordsOf,
  TICKET_CODES,
  uninstallOfflineTestEnvironment,
  type OfflineFakeServer,
  type OfflineTestEnvironment,
} from './offlineTestUtils';
import type { CheckInPackResponse } from '../../types/api';

type LegacyStore = 'keys' | 'packs' | 'outbox';

let env: OfflineTestEnvironment;
let server: OfflineFakeServer;
let v1Data: MemoryOfflineStoreData;
let v1: OfflineStoreBackend<LegacyStore>;
let v1Key: CryptoKey;
let pack: CheckInPackResponse;

async function v1Encrypt(value: unknown) {
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const ciphertext = await crypto.subtle.encrypt({ name: 'AES-GCM', iv }, v1Key, new TextEncoder().encode(JSON.stringify(value)));
  return { iv, ciphertext, updatedAt: new Date(env.clock.wall + Math.random() * 1000).toISOString() };
}

async function v1Entries(eventId: string): Promise<Array<{ id: string }> | null> {
  const blob = v1Data.get('outbox')?.get(eventId) as { iv: Uint8Array; ciphertext: ArrayBuffer } | undefined;
  if (!blob) return null;
  const plain = await crypto.subtle.decrypt({ name: 'AES-GCM', iv: new Uint8Array(blob.iv) }, v1Key, blob.ciphertext);
  return JSON.parse(new TextDecoder().decode(plain)) as Array<{ id: string }>;
}

function v1Entry(index: number) {
  return {
    id: `offline-${crypto.randomUUID()}`,
    event_id: EVENT_E,
    ticket_id: TICKET_CODES[index],
    method: 'manual',
    scanned_at: new Date(env.clock.wall - (5 - index) * 60_000).toISOString(),
    ticket_code_hash: pack.entries[index].ticket_code_hash,
    participant_name: pack.entries[index].participant_name,
    participant_type: 'attendee',
  };
}

async function seedV1(options: { roster: boolean; entries: number }) {
  if (options.roster) await v1.put('packs', EVENT_E, await v1Encrypt({ pack, downloadedAt: pack.generated_at }));
  const entries = Array.from({ length: options.entries }, (_, index) => v1Entry(index));
  await v1.put('outbox', EVENT_E, await v1Encrypt(entries));
  return entries;
}

function legacyBookkeeping(): Record<string, unknown> | undefined {
  return env.data.get('meta')?.get('legacy') as Record<string, unknown> | undefined;
}

beforeEach(async () => {
  env = installOfflineTestEnvironment();
  vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(true);
  v1Data = new Map();
  v1 = createMemoryOfflineStoreBackend<LegacyStore>(v1Data);
  setLegacyOfflineBackendForTests(v1);
  v1Key = await crypto.subtle.generateKey({ name: 'AES-GCM', length: 256 }, false, ['encrypt', 'decrypt']);
  await v1.put('keys', 'aes-gcm-primary', v1Key);
  pack = await makePack(EVENT_E, env.clock.wall);
  server = installOfflineServer(env, makeTestUser(OWNER_A, 'Staff An'));
  server.responders.push((req) =>
    req.url === `/api/v1/admin/events/${EVENT_E}/check-in-pack` ? Response.json(pack) : undefined,
  );
});

afterEach(() => {
  uninstallOfflineTestEnvironment();
  setLegacyOfflineBackendForTests(null);
  vi.restoreAllMocks();
});

describe('MA-T13-20: v1 data is moved once', () => {
  it('authenticated as U: entries become U\'s minimized records, the v1 roster goes, a v2 roster is downloaded', async () => {
    const entries = await seedV1({ roster: true, entries: 2 });
    actAs(OWNER_A);
    expect(await runLegacyMove(OWNER_A)).toBe('moved');

    const moved = await listOwnPending(EVENT_E);
    expect(moved.map((r) => r.entryId).sort()).toEqual(entries.map((e) => e.id).sort());
    expect(moved.every((r) => r.syncClosesAt === pack.event.sync_closes_at)).toBe(true);
    for (const record of pendingRecordsOf(env.data, OWNER_A)) {
      expect(JSON.stringify({ ...record, iv: null, ciphertext: null })).not.toContain(pack.entries[0].participant_name);
    }
    // The v1 roster went and, with nothing left in v1, the v1 database too.
    expect(v1Data.size).toBe(0);
    // The automatic v2 roster download ran while check-in is open (A1).
    expect(server.requests.some((r) => r.url === `/api/v1/admin/events/${EVENT_E}/check-in-pack`)).toBe(true);
    expect(await loadOfflinePack(EVENT_E)).not.toBeNull();
    expect(legacyBookkeeping()).toBeUndefined();
  });

  it('guest first bootstrap: entries are unattributed, stay in v1, and are never shown or attributed later', async () => {
    await seedV1({ roster: false, entries: 2 });
    actAsGuest();
    expect(await runLegacyMove(null)).toBe('moved');
    expect((await v1Entries(EVENT_E))?.length).toBe(2);
    const processed = Object.values((legacyBookkeeping()?.processed ?? {}) as Record<string, { state: string }>);
    expect(processed.map((p) => p.state)).toEqual(['unattributed', 'unattributed']);

    actAs(OWNER_A);
    await runLegacyMove(OWNER_A);
    expect(await countOwnPending()).toBe(0);
    expect(server.syncRequests()).toHaveLength(0);
    expect((await v1Entries(EVENT_E))?.length).toBe(2);
  });

  it('a pre-update tab appending during the move keeps its blob; the next move classifies the new entry', async () => {
    const entries = await seedV1({ roster: true, entries: 2 });
    const base = v1;
    let append: (() => Promise<void>) | null = async () => {
      await base.put('outbox', EVENT_E, await v1Encrypt([...entries, v1Entry(2)]));
    };
    const racing: OfflineStoreBackend<LegacyStore> = {
      ...base,
      transaction: async (stores, fn) => {
        const pending = append;
        append = null;
        if (pending) await pending();
        return base.transaction(stores, fn);
      },
    };
    setLegacyOfflineBackendForTests(racing);
    actAs(OWNER_A);
    await runLegacyMove(OWNER_A);
    // The rewrite gave up: nothing appended was lost, and the moved entries were written first.
    expect((await v1Entries(EVENT_E))?.map((e) => e.id)).toHaveLength(3);
    expect(await countOwnPending(EVENT_E)).toBe(2);

    await runLegacyMove(OWNER_A);
    expect(await countOwnPending(EVENT_E)).toBe(3);
    expect(v1Data.size).toBe(0);
  });
});

describe('MA-T13-21: never re-attributed', () => {
  it('entries attributed to U never move to B; U gets them once the deadline is known', async () => {
    // Offline, without a v1 roster: no deadline yet, the entries are attributed to U only.
    await seedV1({ roster: false, entries: 2 });
    vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
    actAs(OWNER_A);
    await runLegacyMove(OWNER_A);
    expect(await countOwnPending()).toBe(0);
    expect(Object.values((legacyBookkeeping()?.processed ?? {}) as Record<string, { state: string; owner: string }>)).toEqual([
      expect.objectContaining({ state: 'attributed', owner: OWNER_A }),
      expect.objectContaining({ state: 'attributed', owner: OWNER_A }),
    ]);

    // The browser signs in as B: nothing moves to B.
    vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(true);
    actAs(OWNER_B);
    await runLegacyMove(OWNER_B);
    expect(await countOwnPending()).toBe(0);
    expect(pendingRecordsOf(env.data, OWNER_B)).toHaveLength(0);

    // U again, online: the public event gives the deadline and U's records are written.
    actAs(OWNER_A);
    await runLegacyMove(OWNER_A);
    expect(await countOwnPending(EVENT_E)).toBe(2);
    actAs(OWNER_B);
    expect(await countOwnPending()).toBe(0);
  });

  it('records moved to U stay U\'s after the browser signs in as B', async () => {
    await seedV1({ roster: true, entries: 2 });
    actAs(OWNER_A);
    await runLegacyMove(OWNER_A);
    const before = JSON.stringify(pendingRecordsOf(env.data, OWNER_A).map((r) => [r.entryId, r.syncClosesAt]));
    actAs(OWNER_B);
    await runLegacyMove(OWNER_B);
    expect(pendingRecordsOf(env.data, OWNER_B)).toHaveLength(0);
    expect(JSON.stringify(pendingRecordsOf(env.data, OWNER_A).map((r) => [r.entryId, r.syncClosesAt]))).toBe(before);
  });

  it('an account operation that goes ahead after a failed move closes attribution', async () => {
    await seedV1({ roster: true, entries: 1 });
    actAs(OWNER_A);
    server.responders.unshift((req) =>
      req.url === '/api/v1/auth/bootstrap' ? Promise.reject(new TypeError('Failed to fetch')) : undefined,
    );
    expect(await runLegacyMoveWithFreshBootstrap()).toBe('failed');
    expect(legacyBookkeeping()?.attributionClosed).toBe(true);

    server.responders.shift();
    await runLegacyMove(OWNER_A);
    expect(await countOwnPending()).toBe(0);
    expect((await v1Entries(EVENT_E))?.length).toBe(1);
  });

  it('a fresh bootstrap decides the identity before an account operation', async () => {
    await seedV1({ roster: true, entries: 1 });
    actAs(OWNER_A);
    expect(await runLegacyMoveWithFreshBootstrap()).toBe('moved');
    expect(server.requests.some((r) => r.url === '/api/v1/auth/bootstrap')).toBe(true);
    expect(await countOwnPending(EVENT_E)).toBe(1);
  });
});
