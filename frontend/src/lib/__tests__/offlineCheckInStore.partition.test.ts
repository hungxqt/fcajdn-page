/**
 * Cross-account isolation of pending check-ins (ADR-multi-account 3.10.2, R2): two staff
 * accounts of the same event on one device. Every owner-scoped path returns only the active
 * account's records; owner-agnostic paths read plaintext metadata only.
 */
import { createElement } from 'react';
import { cleanup, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  applySyncResults,
  countOwnPending,
  discardOwnPending,
  getOwnPendingSummary,
  listOwnPending,
  listOwnPendingEntryIds,
  listOwnQuarantined,
  loadOfflinePack,
  runOfflineStoreMaintenance,
  saveOfflinePack,
  searchOfflinePackGuests,
  verifyOfflineCredential,
} from '../offlineCheckInStore';
import { noteOwnerSessionExpiry } from '../offlineSession';
import { discardOwnPendingCheckIns, syncOwnPendingCheckIns } from '../offlineSync';
import { useOwnPendingCheckIns } from '../../hooks/useOwnPendingCheckIns';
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
  storeEntries,
  TICKET_CODES,
  uninstallOfflineTestEnvironment,
  type OfflineTestEnvironment,
} from './offlineTestUtils';

const STAFF = { id: 'staff', name: 'Gate staff' };
let env: OfflineTestEnvironment;

async function scanAs(owner: string, codes: readonly string[]): Promise<string[]> {
  actAs(owner);
  noteOwnerSessionExpiry(owner, 8 * 3600);
  await saveOfflinePack(await makePack(EVENT_E, env.clock.wall));
  const ids: string[] = [];
  for (const code of codes) {
    const result = await verifyOfflineCredential(EVENT_E, { method: 'manual', ticket_id: code }, STAFF);
    if (result.kind !== 'verified' || !result.queued.entryId) throw new Error('not queued');
    ids.push(result.queued.entryId);
  }
  return ids;
}

function PendingCount() {
  const summary = useOwnPendingCheckIns();
  return createElement('output', null, summary ? `count:${summary.count}` : 'loading');
}

beforeEach(() => {
  env = installOfflineTestEnvironment();
  vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(true);
});

afterEach(() => {
  cleanup();
  uninstallOfflineTestEnvironment();
  vi.restoreAllMocks();
});

describe('partitions by owner', () => {
  it('MA-T4-05 / MA-T13-15: B lists, counts, decrypts, syncs and discards only B\'s records', async () => {
    const aIds = await scanAs(OWNER_A, TICKET_CODES.slice(0, 3));
    const bIds = await scanAs(OWNER_B, TICKET_CODES.slice(3, 4));
    actAs(OWNER_B);

    expect((await listOwnPending(EVENT_E)).map((r) => r.entryId)).toEqual(bIds);
    expect(await countOwnPending(EVENT_E)).toBe(1);
    expect(await countOwnPending()).toBe(1);
    expect(await getOwnPendingSummary()).toMatchObject({ count: 1, events: [{ eventId: EVENT_E, count: 1 }] });
    expect(await listOwnPendingEntryIds(EVENT_E)).toEqual(bIds);
    expect(await listOwnQuarantined()).toEqual({ count: 0, events: [] });

    // A's ids under B's identity touch nothing of A's.
    expect(await discardOwnPending(EVENT_E, aIds)).toBe(0);
    await applySyncResults(EVENT_E, aIds, {
      checked_in_count: 3,
      already_checked_in_count: 0,
      conflict_count: 0,
      results: aIds.map(() => ({ ticket_id: 'x', outcome: 'checked_in' as const, reason: null, receipt: null })),
      summary: { checked_in_total: 3, checked_in_attendees: 3, checked_in_speakers: 0 },
    });
    expect(pendingRecordsOf(env.data, OWNER_A)).toHaveLength(3);

    // The account menu notice counts B's records only.
    render(createElement(PendingCount));
    expect(await screen.findByText('count:1')).toBeInTheDocument();
    cleanup();

    // Sync sends B's record only, as B.
    const server = installOfflineServer(env, makeTestUser(OWNER_B, 'Staff Binh'));
    await syncOwnPendingCheckIns();
    const [sync] = server.syncRequests();
    expect(sync.headers.get('X-Account-Context')).toBe(OWNER_B);
    expect((sync.body as { entries: Array<{ ticket_id: string }> }).entries.map((e) => e.ticket_id)).toEqual([TICKET_CODES[3]]);
    expect(pendingRecordsOf(env.data, OWNER_A)).toHaveLength(3);
    expect(pendingRecordsOf(env.data, OWNER_B)).toHaveLength(0);

    // Discard is unavailable to B for A's records: B has none left, A's stay.
    expect(await discardOwnPendingCheckIns(EVENT_E, 3)).toEqual({ kind: 'nothing' });
    expect(pendingRecordsOf(env.data, OWNER_A)).toHaveLength(3);
    expect(server.requests.some((r) => r.url === '/api/v1/me/offline-check-ins/discards')).toBe(false);
  });

  it('B cannot read A\'s roster, and an anonymous or unknown tab reads nothing', async () => {
    await scanAs(OWNER_A, TICKET_CODES.slice(0, 2));
    actAs(OWNER_B);
    expect(await loadOfflinePack(EVENT_E)).toBeNull();
    expect(await searchOfflinePackGuests(EVENT_E, 'Tran')).toEqual([]);
    actAsGuest();
    expect(await countOwnPending()).toBe(0);
    expect(await listOwnPending(EVENT_E)).toEqual([]);
    expect(await loadOfflinePack(EVENT_E)).toBeNull();
    const result = await verifyOfflineCredential(EVENT_E, { method: 'manual', ticket_id: TICKET_CODES[2] }, STAFF);
    expect(result).toMatchObject({ kind: 'error', code: 'offline_identity_unknown' });
    expect(pendingRecordsOf(env.data, OWNER_A)).toHaveLength(2);
  });

  it('MA-T4-05: a record copied under B\'s key fails AAD verification and is quarantined, never read', async () => {
    const [aId] = await scanAs(OWNER_A, TICKET_CODES.slice(0, 1));
    await scanAs(OWNER_B, TICKET_CODES.slice(1, 2));
    const pending = env.data.get('pending')!;
    const original = pending.get(`${OWNER_A}:${EVENT_E}:${aId}`) as Record<string, unknown>;
    const bKeyId = (env.data.get('keys')!.get(`pending:${OWNER_B}`) as { id: string }).id;
    // Re-labelled as B's, pointing at B's key: the ciphertext still belongs to A's key and AAD.
    pending.set(`${OWNER_B}:${EVENT_E}:${aId}`, { ...original, ownerPid: OWNER_B, keyId: bKeyId });

    actAs(OWNER_B);
    const readable = await listOwnPending(EVENT_E);
    expect(readable.map((r) => r.ticketId)).toEqual([TICKET_CODES[1]]);
    expect(storeEntries(env.data, 'quarantine').map(([key]) => key)).toEqual([`pending:${OWNER_B}:${EVENT_E}:${aId}`]);
    // A's own record is untouched.
    expect(pending.get(`${OWNER_A}:${EVENT_E}:${aId}`)).toEqual(original);
  });

  it('owner-agnostic maintenance reads plaintext only and changes no other owner\'s record', async () => {
    await scanAs(OWNER_A, TICKET_CODES.slice(0, 2));
    const before = JSON.stringify(storeEntries(env.data, 'pending').map(([key, value]) => [key, (value as { queuedAt: string }).queuedAt]));
    actAs(OWNER_B);
    env.confirmServerTime();
    const decrypt = vi.spyOn(crypto.subtle, 'decrypt');
    await runOfflineStoreMaintenance();
    expect(decrypt).not.toHaveBeenCalled();
    expect(JSON.stringify(storeEntries(env.data, 'pending').map(([key, value]) => [key, (value as { queuedAt: string }).queuedAt]))).toBe(before);
    // A's roster is not B's: it went with the active-account rule.
    expect(env.data.get('rosters')?.has(`${OWNER_A}:${EVENT_E}`)).toBe(false);
  });
});
