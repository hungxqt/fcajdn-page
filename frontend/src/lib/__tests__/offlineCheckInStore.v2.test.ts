/**
 * Offline check-in store v2 (ADR-multi-account 3.10, the user's decision R1-R10, revision 4 A3,
 * A13, A15). The categories are the user's (ADR 9.1); test names carry the THREAT-MODEL T13 IDs.
 * A restart is a new store instance on the same Map backend.
 */
import { createElement, useLayoutEffect } from 'react';
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import storeSource from '../offlineCheckInStore.ts?raw';
import * as store from '../offlineCheckInStore';
import {
  countOwnPending,
  deleteOfflinePack,
  discardOwnPending,
  endRetentionForEvent,
  getOwnPendingSummary,
  listOwnPending,
  listOwnQuarantined,
  loadOfflinePack,
  OFFLINE_STORAGE_UNAVAILABLE_MESSAGE,
  purgeRostersNotOwnedBy,
  runOfflineStoreMaintenance,
  saveOfflinePack,
  setQuarantineEventDeadline,
  verifyOfflineCredential,
} from '../offlineCheckInStore';
import { noteOwnerSessionExpiry } from '../offlineSession';
import { setOfflineStoreBackendForTests } from '../offlineStoreBackend';
import { apiFetch } from '../api';
import { requestTransition, runSessionEndHandlers } from '../requestIdentity';
import { syncOwnPendingCheckIns } from '../offlineSync';
import { AuthProvider, useAuth } from '../../context/AuthContext';
import {
  actAs,
  DAY,
  EVENT_E,
  EVENT_F,
  HOUR,
  installOfflineServer,
  installOfflineTestEnvironment,
  jsonError,
  makePack,
  makeTestUser,
  OWNER_A,
  OWNER_B,
  pendingRecordsOf,
  storeEntries,
  TICKET_CODES,
  GUEST_NAMES,
  uninstallOfflineTestEnvironment,
  type OfflineTestEnvironment,
} from './offlineTestUtils';

const STAFF = { id: 'staff', name: 'Gate staff' };
const userA = makeTestUser(OWNER_A, 'Staff An');

let env: OfflineTestEnvironment;

async function seedOwner(
  owner: string,
  eventId: string,
  scans: number,
  options?: { endsInMs?: number; sessionSeconds?: number; act?: boolean },
) {
  if (options?.act !== false) actAs(owner);
  noteOwnerSessionExpiry(owner, options?.sessionSeconds ?? 8 * 3600);
  const pack = await makePack(eventId, env.clock.wall, { endsInMs: options?.endsInMs });
  await saveOfflinePack(pack);
  const entryIds: string[] = [];
  for (let index = 0; index < scans; index += 1) {
    const result = await verifyOfflineCredential(eventId, { method: 'manual', ticket_id: TICKET_CODES[index] }, STAFF);
    if (result.kind !== 'verified' || !result.queued.entryId) throw new Error('scan was not queued');
    entryIds.push(result.queued.entryId);
  }
  return { pack, entryIds };
}

function rosterCount(): number {
  return env.data.get('rosters')?.size ?? 0;
}

function hasKey(name: string): boolean {
  return env.data.get('keys')?.has(name) ?? false;
}

beforeEach(() => {
  env = installOfflineTestEnvironment('2026-12-20T09:00:00Z');
  vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(true);
});

afterEach(() => {
  cleanup();
  uninstallOfflineTestEnvironment();
  vi.restoreAllMocks();
});

describe('stored records and keys (R1, R5)', () => {
  it('MA-T13-18: one minimized, encrypted record per scan; no attendee name, email or participation type', async () => {
    const { pack } = await seedOwner(OWNER_A, EVENT_E, 2);
    const records = pendingRecordsOf(env.data, OWNER_A);
    expect(records).toHaveLength(2);
    for (const record of records) {
      expect(Object.keys(record).sort()).toEqual(
        ['ciphertext', 'entryId', 'eventId', 'iv', 'keyId', 'ownerPid', 'queuedAt', 'syncClosesAt', 'v'],
      );
      expect(record.ownerPid).toBe(OWNER_A);
      expect(record.eventId).toBe(EVENT_E);
      expect(record.syncClosesAt).toBe(pack.event.sync_closes_at);
      const plaintext = JSON.stringify({ ...record, iv: null, ciphertext: null });
      for (const name of GUEST_NAMES) expect(plaintext).not.toContain(name);
      expect(plaintext).not.toMatch(/example\.com|attendee|speaker/);
      expect(new Uint8Array(record.iv as Uint8Array)).toHaveLength(12);

      // Decrypted: exactly what the sync API needs.
      const key = (env.data.get('keys')!.get(`pending:${OWNER_A}`) as { key: CryptoKey }).key;
      const aad = `eventhub:offline-checkin:v2:pending:${OWNER_A}:${EVENT_E}:${record.entryId}:${record.syncClosesAt}`;
      const plain = await crypto.subtle.decrypt(
        { name: 'AES-GCM', iv: new Uint8Array(record.iv as Uint8Array), additionalData: new TextEncoder().encode(aad) },
        key,
        record.ciphertext as ArrayBuffer,
      );
      const payload = JSON.parse(new TextDecoder().decode(plain)) as Record<string, unknown>;
      expect(Object.keys(payload).sort()).toEqual(['method', 'scanned_at', 'ticket_code_hash', 'ticket_id']);
      expect(JSON.stringify(payload)).not.toMatch(/Tran|Nguyen|example\.com/);
    }
    // Two non-extractable AES-GCM-256 keys for this owner, one per data class.
    for (const name of [`roster:${OWNER_A}`, `pending:${OWNER_A}`]) {
      const stored = env.data.get('keys')!.get(name) as { key: CryptoKey };
      expect(stored.key.extractable).toBe(false);
      expect(stored.key.algorithm).toMatchObject({ name: 'AES-GCM', length: 256 });
    }
    // The roster is bound to its owner and event too.
    const roster = env.data.get('rosters')!.get(`${OWNER_A}:${EVENT_E}`) as { iv: Uint8Array; ciphertext: ArrayBuffer };
    const rosterKey = (env.data.get('keys')!.get(`roster:${OWNER_A}`) as { key: CryptoKey }).key;
    await expect(
      crypto.subtle.decrypt(
        {
          name: 'AES-GCM',
          iv: new Uint8Array(roster.iv),
          additionalData: new TextEncoder().encode(`eventhub:offline-checkin:v2:roster:${OWNER_B}:${EVENT_E}`),
        },
        rosterKey,
        roster.ciphertext,
      ),
    ).rejects.toThrow();
  });

  it('MA-T13-23: asks for persistent storage once, when the first pending record is written', async () => {
    const persist = vi.fn().mockResolvedValue(true);
    Object.defineProperty(navigator, 'storage', { configurable: true, value: { persist } });
    try {
      await seedOwner(OWNER_A, EVENT_E, 0);
      expect(persist).not.toHaveBeenCalled();
      await verifyOfflineCredential(EVENT_E, { method: 'manual', ticket_id: TICKET_CODES[0] }, STAFF);
      expect(persist).toHaveBeenCalledTimes(1);
      await verifyOfflineCredential(EVENT_E, { method: 'manual', ticket_id: TICKET_CODES[1] }, STAFF);
      await verifyOfflineCredential(EVENT_E, { method: 'manual', ticket_id: TICKET_CODES[2] }, STAFF);
      expect(persist).toHaveBeenCalledTimes(1);
    } finally {
      Reflect.deleteProperty(navigator, 'storage');
    }
  });

  it('MA-T13-28: without IndexedDB, offline scanning is refused, nothing is kept in memory, the roster may live in memory', async () => {
    setOfflineStoreBackendForTests(null);
    expect(typeof indexedDB).toBe('undefined');
    actAs(OWNER_A);
    noteOwnerSessionExpiry(OWNER_A, 8 * 3600);
    const pack = await makePack(EVENT_E, env.clock.wall);
    await saveOfflinePack(pack);
    expect((await loadOfflinePack(EVENT_E))?.pack.entries).toHaveLength(TICKET_CODES.length);

    const result = await verifyOfflineCredential(EVENT_E, { method: 'manual', ticket_id: TICKET_CODES[0] }, STAFF);
    expect(result).toEqual({
      kind: 'error',
      code: 'offline_storage_unavailable',
      message: OFFLINE_STORAGE_UNAVAILABLE_MESSAGE,
    });
    expect(OFFLINE_STORAGE_UNAVAILABLE_MESSAGE).toBe('This device cannot store offline check-ins.');
    expect(await countOwnPending(EVENT_E)).toBe(0);
    await expect(
      store.queuePendingCheckIn({
        eventId: EVENT_E,
        ticketId: TICKET_CODES[1],
        ticketCodeHash: pack.entries[1].ticket_code_hash,
        method: 'manual',
        scannedAt: new Date(env.clock.wall).toISOString(),
        syncClosesAt: pack.event.sync_closes_at,
      }),
    ).rejects.toThrow(OFFLINE_STORAGE_UNAVAILABLE_MESSAGE);
    expect(await countOwnPending()).toBe(0);
  });
});

/** AuthProvider with a probe; records what the store held when the guest UI was first committed. */
const guestRender: { snapshot: { rosters: number; rosterKey: boolean; pending: number } | null } = { snapshot: null };
const signOutResults: string[] = [];

function AuthProbe() {
  const auth = useAuth();
  const { status } = auth;
  useLayoutEffect(() => {
    if (status === 'unauthenticated' && guestRender.snapshot === null) {
      guestRender.snapshot = {
        rosters: rosterCount(),
        rosterKey: hasKey(`roster:${OWNER_A}`),
        pending: pendingRecordsOf(env.data, OWNER_A).length,
      };
    }
  }, [status]);
  return createElement(
    'div',
    null,
    createElement('span', { 'data-testid': 'status' }, `${auth.status}:${auth.user?.id ?? 'none'}`),
    createElement(
      'button',
      { type: 'button', onClick: () => void auth.logout().then((r) => signOutResults.push(r), () => undefined) },
      'Sign out now',
    ),
    createElement(
      'button',
      { type: 'button', onClick: () => void auth.logoutAll().then((r) => signOutResults.push(r), () => undefined) },
      'Sign out everywhere',
    ),
  );
}

async function renderSignedIn() {
  guestRender.snapshot = null;
  signOutResults.length = 0;
  const server = installOfflineServer(env, userA);
  render(createElement(MemoryRouter, null, createElement(AuthProvider, null, createElement(AuthProbe))));
  await screen.findByText(`authenticated:${OWNER_A}`);
  // Let the first bootstrap's follow-up (legacy move, sync of nothing) finish before seeding.
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 0));
  });
  return server;
}

describe('session ends keep pending check-ins and purge rosters (R4, R10)', () => {
  it('MA-T13-01: a 401 and a guest bootstrap keep the 3 records and purge the roster before the guest UI renders', async () => {
    const server = await renderSignedIn();
    const { pack } = await seedOwner(OWNER_A, EVENT_E, 3, { act: false });
    expect(rosterCount()).toBe(1);
    // A slower IndexedDB: the guest state must still wait for the purge.
    const base = env.backend;
    setOfflineStoreBackendForTests({
      ...base,
      transaction: async (stores, fn) => {
        await new Promise((resolve) => setTimeout(resolve, 30));
        return base.transaction(stores, fn);
      },
    });

    server.cookieUser = null;
    server.responders.push((req) => (req.url === '/api/v1/me' ? jsonError(401, 'unauthorized') : undefined));
    await act(async () => {
      await apiFetch('/api/v1/me').catch(() => undefined);
    });
    await screen.findByText('unauthenticated:none');

    expect(guestRender.snapshot).toEqual({ rosters: 0, rosterKey: false, pending: 3 });
    const records = pendingRecordsOf(env.data, OWNER_A);
    expect(records).toHaveLength(3);
    expect(records.every((r) => r.ownerPid === OWNER_A && r.syncClosesAt === pack.event.sync_closes_at)).toBe(true);
    expect(hasKey(`pending:${OWNER_A}`)).toBe(true);
  });

  it('MA-T13-02: offline, the local session deadline purges the roster by the timer and again at the next open', async () => {
    await seedOwner(OWNER_A, EVENT_E, 2, { sessionSeconds: 3600 });
    vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
    const fetchSpy = vi.spyOn(globalThis, 'fetch');

    env.clock.advance(HOUR);
    await runOfflineStoreMaintenance();
    expect(rosterCount()).toBe(0);
    expect(hasKey(`roster:${OWNER_A}`)).toBe(false);
    expect(pendingRecordsOf(env.data, OWNER_A)).toHaveLength(2);
    expect(fetchSpy).not.toHaveBeenCalled();

    // A roster written later, then the browser restarts after its local deadline: purged at open.
    vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(true);
    noteOwnerSessionExpiry(OWNER_A, 3600);
    await saveOfflinePack(await makePack(EVENT_E, env.clock.wall));
    expect(rosterCount()).toBe(1);
    vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
    env.clock.advance(2 * HOUR);
    env.restart();
    actAs(OWNER_A);
    expect(await loadOfflinePack(EVENT_E)).toBeNull();
    expect(rosterCount()).toBe(0);
    expect(await countOwnPending(EVENT_E)).toBe(2);
    expect(fetchSpy).not.toHaveBeenCalled();
  });

  it('MA-T13-03: a chooser bootstrap after a revocation purges the roster and keeps the records', async () => {
    const server = await renderSignedIn();
    await seedOwner(OWNER_A, EVENT_E, 3, { act: false });

    // The password changed elsewhere: this session is gone, another account remains (chooser).
    server.cookieUser = null;
    server.multiAccount = { enabled: true, account_count: 1 };
    await act(async () => {
      await requestTransition('broadcast');
    });
    await screen.findByText('unauthenticated:none');
    expect(rosterCount()).toBe(0);
    expect(pendingRecordsOf(env.data, OWNER_A)).toHaveLength(3);
  });

  it.each([
    ['MA-T13-04', 'suspended'],
    ['MA-T13-05', 'deactivated'],
  ] as const)('%s: a %s owner keeps the records, loses the roster, and nothing is synced', async (_id, status) => {
    const server = await renderSignedIn();
    await seedOwner(OWNER_A, EVENT_E, 3, { act: false });

    server.cookieUser = { ...userA, status };
    await act(async () => {
      await requestTransition('broadcast');
    });
    await screen.findByText('unauthenticated:none');
    expect(rosterCount()).toBe(0);
    expect(pendingRecordsOf(env.data, OWNER_A)).toHaveLength(3);
    expect(server.syncRequests()).toHaveLength(0);
  });

  it.each([
    ['Logout Current', 'Sign out now', '/api/v1/auth/logout'],
    ['Logout All Devices', 'Sign out everywhere', '/api/v1/auth/logout-all'],
  ])('MA-T13-06: %s with "Sign out and keep them" keeps every record; rosters go after the server confirmed', async (_name, button, path) => {
    const server = await renderSignedIn();
    await seedOwner(OWNER_A, EVENT_E, 3, { act: false });
    let rostersWhenServerAnswered = -1;
    server.responders.push((req) => {
      if (req.url === path && req.method === 'POST') rostersWhenServerAnswered = rosterCount();
      return undefined;
    });

    fireEvent.click(screen.getByRole('button', { name: button }));
    fireEvent.click(await screen.findByRole('button', { name: 'Sign out and keep them' }));
    await screen.findByText('unauthenticated:none');

    expect(rostersWhenServerAnswered).toBe(1);
    await waitFor(() => expect(rosterCount()).toBe(0));
    expect(pendingRecordsOf(env.data, OWNER_A)).toHaveLength(3);
    expect(signOutResults).toEqual(['signed_out']);
  });

  it('MA-T13-06: a tab answered 409 signed_out (another tab signed the account out) deletes no record', async () => {
    const server = await renderSignedIn();
    await seedOwner(OWNER_A, EVENT_E, 3, { act: false });
    server.cookieUser = null;
    server.responders.push((req) =>
      req.url === '/api/v1/me'
        ? jsonError(409, 'account_context_mismatch', { reason: 'signed_out' })
        : undefined,
    );
    await act(async () => {
      await apiFetch('/api/v1/me').catch(() => undefined);
    });
    await screen.findByText('unauthenticated:none');
    expect(pendingRecordsOf(env.data, OWNER_A)).toHaveLength(3);
    expect(rosterCount()).toBe(0);
  });

  it('the session-end handler that replaced the v1 wipe (D12) purges rosters only', async () => {
    await seedOwner(OWNER_A, EVENT_E, 2);
    await runSessionEndHandlers({ reason: 'signed_out', userId: OWNER_A });
    await waitFor(() => expect(rosterCount()).toBe(0));
    expect(pendingRecordsOf(env.data, OWNER_A)).toHaveLength(2);
  });
});

describe('re-authentication and restart (R6, R10)', () => {
  it('MA-T13-10: after a new session the owner sees and syncs the records; syncClosesAt never changes', async () => {
    const { pack, entryIds } = await seedOwner(OWNER_A, EVENT_E, 2);
    const scans = (await listOwnPending(EVENT_E)).map((r) => r.scannedAt);

    // The session ended; the owner signs in again on a new page.
    env.restart();
    actAs(OWNER_A);
    env.clock.advance(HOUR);
    env.confirmServerTime();
    const again = await listOwnPending(EVENT_E);
    expect(again.map((r) => r.entryId).sort()).toEqual([...entryIds].sort());
    expect(again.every((r) => r.syncClosesAt === pack.event.sync_closes_at)).toBe(true);

    const server = installOfflineServer(env, userA);
    const run = await syncOwnPendingCheckIns();
    expect(run.events[0]).toMatchObject({ eventId: EVENT_E, sent: 2, answered: 2, error: null, remaining: 0 });
    const [sync] = server.syncRequests();
    expect(sync.headers.get('X-Account-Context')).toBe(OWNER_A);
    expect((sync.body as { entries: Array<{ scanned_at: string }> }).entries.map((e) => e.scanned_at)).toEqual(scans);
    expect(pendingRecordsOf(env.data, OWNER_A)).toHaveLength(0);
    // The pending key goes with the owner's last record.
    expect(hasKey(`pending:${OWNER_A}`)).toBe(false);
  });

  it('MA-T13-11: a new store instance keeps records, owners and deadlines; expired records and rosters go at open', async () => {
    // A: event E ends in 48 h; event F ended an hour from now (its sync closes in 25 h).
    const longSession = 30 * 3600;
    const e = await seedOwner(OWNER_A, EVENT_E, 2, { endsInMs: 48 * HOUR, sessionSeconds: longSession });
    const f = await seedOwner(OWNER_A, EVENT_F, 1, { endsInMs: HOUR, sessionSeconds: longSession });
    // B: one record of E.
    await seedOwner(OWNER_B, EVENT_E, 1, { endsInMs: 48 * HOUR });
    const before = storeEntries(env.data, 'pending').map(([key, value]) => [key, (value as { syncClosesAt: string }).syncClosesAt]);

    // Restart within every deadline: nothing changes.
    env.restart();
    env.confirmServerTime();
    actAs(OWNER_A);
    expect(await countOwnPending()).toBe(3);
    expect(storeEntries(env.data, 'pending').map(([key, value]) => [key, (value as { syncClosesAt: string }).syncClosesAt])).toEqual(before);
    expect((await listOwnPending(EVENT_E)).every((r) => r.syncClosesAt === e.pack.event.sync_closes_at)).toBe(true);

    // Restart after F's sync deadline: F's record and F's roster go at open; E's stay.
    env.clock.advance(26 * HOUR);
    env.restart();
    env.confirmServerTime();
    actAs(OWNER_A);
    expect(await countOwnPending(EVENT_F)).toBe(0);
    expect(await countOwnPending(EVENT_E)).toBe(2);
    expect(env.data.get('rosters')!.has(`${OWNER_A}:${EVENT_F}`)).toBe(false);
    expect(f.entryIds).toHaveLength(1);
    // Only the current identity reads; B's record is still there for B.
    actAs(OWNER_B);
    expect(await countOwnPending()).toBe(1);
  });
});

describe('retention end (R6, A3)', () => {
  async function seedE() {
    return seedOwner(OWNER_A, EVENT_E, 2, { endsInMs: HOUR, sessionSeconds: 40 * 3600 });
  }

  it('MA-T13-13: online, records go at the server-confirmed deadline and never earlier', async () => {
    const { pack } = await seedE();
    const deadline = Date.parse(pack.event.sync_closes_at);
    env.clock.advance(deadline - 1_000 - env.clock.wall);
    env.confirmServerTime(deadline - 1_000);
    await runOfflineStoreMaintenance();
    expect(await countOwnPending(EVENT_E)).toBe(2);

    env.clock.advance(2_000);
    env.confirmServerTime(deadline + 1_000);
    await runOfflineStoreMaintenance();
    expect(await countOwnPending(EVENT_E)).toBe(0);
  });

  it('MA-T13-13: offline, a clock set forward 2 days after the offset was learned deletes nothing until a server response', async () => {
    await seedE();
    env.confirmServerTime();
    vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
    env.clock.setWall(env.clock.wall + 2 * DAY);
    await runOfflineStoreMaintenance();
    expect(await countOwnPending(EVENT_E)).toBe(2);
    // Past their local deadline they are hidden from sync, not deleted.
    expect(await listOwnPending(EVENT_E)).toEqual([]);

    // Reconnected: the server's time is the real one, before the deadline.
    env.clock.setWall(env.clock.wall - 2 * DAY);
    env.confirmServerTime();
    await runOfflineStoreMaintenance();
    expect(await listOwnPending(EVENT_E)).toHaveLength(2);
  });

  it('MA-T13-13: offline, a clock set back 2 days keeps the records until the next confirmed check', async () => {
    const { pack } = await seedE();
    env.confirmServerTime();
    const deadline = Date.parse(pack.event.sync_closes_at);
    // Real time passes the deadline while the device clock is set back.
    env.clock.advance(deadline - env.clock.wall + HOUR);
    env.clock.setWall(env.clock.wall - 2 * DAY);
    await runOfflineStoreMaintenance();
    expect(await countOwnPending(EVENT_E)).toBe(2);

    env.confirmServerTime(deadline + HOUR);
    await runOfflineStoreMaintenance();
    expect(await countOwnPending(EVENT_E)).toBe(0);
  });

  it('MA-T13-13: the sync endpoint\'s check_in_window_closed ends retention for that event only', async () => {
    await seedOwner(OWNER_A, EVENT_E, 2);
    await seedOwner(OWNER_A, EVENT_F, 1);
    actAs(OWNER_A);
    await endRetentionForEvent(EVENT_E);
    expect(await countOwnPending(EVENT_E)).toBe(0);
    expect(await countOwnPending(EVENT_F)).toBe(1);
  });

  it('MA-T13-14: a record whose deadline, owner or key changed fails AAD and goes to quarantine, never synced', async () => {
    const { entryIds, pack } = await seedOwner(OWNER_A, EVENT_E, 3, { endsInMs: HOUR, sessionSeconds: 40 * 3600 });
    const pending = env.data.get('pending')!;
    const keyOf = (id: string) => `${OWNER_A}:${EVENT_E}:${id}`;
    // 1: a later deadline. 2: copied under another owner's key. 3: encrypted with another key.
    const later = new Date(Date.parse(pack.event.sync_closes_at) + 10 * DAY).toISOString();
    pending.set(keyOf(entryIds[0]), { ...(pending.get(keyOf(entryIds[0])) as object), syncClosesAt: later });
    const moved = pending.get(keyOf(entryIds[1])) as Record<string, unknown>;
    pending.delete(keyOf(entryIds[1]));
    pending.set(`${OWNER_B}:${EVENT_E}:${entryIds[1]}`, { ...moved, ownerPid: OWNER_B });
    pending.set(keyOf(entryIds[2]), { ...(pending.get(keyOf(entryIds[2])) as object), keyId: 'another-key' });

    expect(await listOwnPending(EVENT_E)).toEqual([]);
    expect(await listOwnQuarantined(EVENT_E)).toEqual({ count: 2, events: [{ eventId: EVENT_E, count: 2 }] });
    actAs(OWNER_B);
    expect(await listOwnPending(EVENT_E)).toEqual([]);
    // B sees no content; the copied record is quarantined in B's namespace, nothing is synced.
    const server = installOfflineServer(env, makeTestUser(OWNER_B, 'Staff Binh'));
    await syncOwnPendingCheckIns();
    expect(server.syncRequests()).toHaveLength(0);
    expect(storeEntries(env.data, 'quarantine')).toHaveLength(3);
    expect(storeEntries(env.data, 'pending')).toHaveLength(0);

    // They leave at the earlier of their plaintext deadline and the event's server deadline.
    await setQuarantineEventDeadline(EVENT_E, new Date(Date.parse(pack.event.ends_at) + DAY).toISOString());
    env.clock.advance(Date.parse(pack.event.sync_closes_at) - env.clock.wall + 1_000);
    env.confirmServerTime();
    await runOfflineStoreMaintenance();
    expect(storeEntries(env.data, 'quarantine')).toHaveLength(0);
  });

  it('MA-T13-27: quarantined records offer no discard, show only their count to their owner, and leave at the deadline', async () => {
    const { entryIds, pack } = await seedOwner(OWNER_A, EVENT_E, 1, { endsInMs: HOUR, sessionSeconds: 40 * 3600 });
    const key = `${OWNER_A}:${EVENT_E}:${entryIds[0]}`;
    const pending = env.data.get('pending')!;
    pending.set(key, { ...(pending.get(key) as object), ciphertext: new ArrayBuffer(32) });
    await listOwnPending(EVENT_E);
    expect(await listOwnQuarantined()).toEqual({ count: 1, events: [{ eventId: EVENT_E, count: 1 }] });
    // The owner's discard only ever removes readable pending records.
    expect(await discardOwnPending(EVENT_E, entryIds)).toBe(0);
    expect(storeEntries(env.data, 'quarantine')).toHaveLength(1);
    actAs(OWNER_B);
    expect(await listOwnQuarantined()).toEqual({ count: 0, events: [] });

    env.clock.advance(Date.parse(pack.event.sync_closes_at) - env.clock.wall + 1_000);
    env.confirmServerTime();
    await runOfflineStoreMaintenance();
    expect(storeEntries(env.data, 'quarantine')).toHaveLength(0);
  });

  it('MA-T13-25 (store): removing the roster after the pack download answered check_in_window_closed keeps the records', async () => {
    await seedOwner(OWNER_A, EVENT_E, 2);
    await deleteOfflinePack(EVENT_E);
    expect(rosterCount()).toBe(0);
    expect(await countOwnPending(EVENT_E)).toBe(2);
  });
});

describe('rosters follow the active account (INV-17, A5)', () => {
  it('an active-account change purges the previous owner\'s rosters and leaves their records', async () => {
    await seedOwner(OWNER_A, EVENT_E, 2);
    await purgeRostersNotOwnedBy(OWNER_B);
    expect(rosterCount()).toBe(0);
    expect(hasKey(`roster:${OWNER_A}`)).toBe(false);
    expect(pendingRecordsOf(env.data, OWNER_A)).toHaveLength(2);
    actAs(OWNER_A);
    expect(await getOwnPendingSummary()).toMatchObject({ count: 2 });
  });
});

// ---------------------------------------------------------------------------------------------
// Deletion-path scan: pending check-ins leave through the three exits only (ADR 3.10.3, R10)
// ---------------------------------------------------------------------------------------------

const ALLOWED_PENDING_DELETERS = new Set(['removePendingRecords', 'quarantinePendingRecord']);
const ALLOWED_EXIT_CALLERS = new Set(['applySyncResults', 'discardOwnPending', 'endRetentionForEvent', 'runRetention']);

function enclosingFunction(source: string, index: number): string | null {
  const before = source.slice(0, index);
  const matches = Array.from(before.matchAll(/(?:async\s+)?function\s+([A-Za-z0-9_]+)\s*[<(]/g));
  return matches.length > 0 ? matches[matches.length - 1][1] : null;
}

/** The argument text of the call whose `(` is at `openIndex` (balanced parentheses). */
function callArguments(source: string, openIndex: number): string {
  let depth = 0;
  for (let index = openIndex; index < source.length; index += 1) {
    if (source[index] === '(') depth += 1;
    else if (source[index] === ')') {
      depth -= 1;
      if (depth === 0) return source.slice(openIndex + 1, index);
    }
  }
  return '';
}

/** Returns the violations of the deletion rules in one store source. */
function scanPendingDeletions(source: string): string[] {
  const violations: string[] = [];
  for (const match of source.matchAll(/\.delete\(\s*PENDING_STORE/g)) {
    const owner = enclosingFunction(source, match.index ?? 0);
    if (!owner || !ALLOWED_PENDING_DELETERS.has(owner)) violations.push(`pending deleted in ${owner}`);
  }
  for (const match of source.matchAll(/\.delete\(\s*QUARANTINE_STORE/g)) {
    const owner = enclosingFunction(source, match.index ?? 0);
    if (owner !== 'removeQuarantinedRecords') violations.push(`quarantine deleted in ${owner}`);
  }
  for (const match of source.matchAll(/removePendingRecords\(/g)) {
    const at = match.index ?? 0;
    if (source.slice(Math.max(0, at - 9), at) === 'function ') continue;
    const owner = enclosingFunction(source, at);
    const args = callArguments(source, at + 'removePendingRecords'.length).trim();
    if (!/'(sync_result|owner_discard|retention_end)'$/.test(args)) {
      violations.push(`exit without a named reason in ${owner}`);
    }
    if (!owner || !ALLOWED_EXIT_CALLERS.has(owner)) violations.push(`exit called from ${owner}`);
  }
  // The quarantine move writes the copy before it removes the original, in one transaction.
  const quarantine = /async function quarantinePendingRecord[\s\S]*?\n}\n/.exec(source)?.[0] ?? '';
  if (!/tx\.put\(QUARANTINE_STORE[\s\S]*tx\.delete\(PENDING_STORE/.test(quarantine)) {
    violations.push('quarantine move does not keep a copy');
  }
  return violations;
}

describe('deletion-path scan (R10)', () => {
  it('finds pending deletions only in the three exits and the quarantine move', () => {
    expect(storeSource).toContain('removePendingRecords');
    expect(scanPendingDeletions(storeSource)).toEqual([]);
  });

  it('flags a new deletion path', () => {
    const extra = `${storeSource}\nasync function wipeOnLogout(backend) {\n  await backend.transaction([PENDING_STORE], async (tx) => tx.delete(PENDING_STORE, 'k'));\n}\n`;
    expect(scanPendingDeletions(extra)).toContain('pending deleted in wipeOnLogout');
    const stray = `${storeSource}\nfunction onSignOut(b) {\n  removePendingRecords(b, ['k'], 'retention_end');\n}\n`;
    expect(scanPendingDeletions(stray)).toContain('exit called from onSignOut');
  });

  it('no other module deletes from the pending or quarantine stores', () => {
    const sources = import.meta.glob<string>('/src/**/*.{ts,tsx}', { query: '?raw', import: 'default', eager: true });
    const offenders = Object.entries(sources)
      .filter(([path]) => path !== '/src/lib/offlineCheckInStore.ts')
      .filter(([path]) => !/\/__tests__\/|\.test\.tsx?$/.test(path))
      .filter(([, source]) => /\.delete\(\s*['"](pending|quarantine)['"]/.test(source) || /PENDING_STORE|QUARANTINE_STORE/.test(source))
      .map(([path]) => path);
    expect(offenders).toEqual([]);
  });

  it('exports no clear-everything function and none of the v1 outbox API', () => {
    for (const name of ['clearOfflineCheckInState', 'clearEventOfflinePack', 'loadOfflineOutbox', 'applyOfflineSyncOutcome']) {
      expect(store).not.toHaveProperty(name);
    }
  });
});
