import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  applySyncResults,
  countOwnPending,
  deleteOfflinePack,
  getOfflinePackSummary,
  listOwnPending,
  loadOfflinePack,
  saveOfflinePack,
  searchOfflinePackGuests,
  sha256TicketCode,
  verifyOfflineCredential,
} from '../offlineCheckInStore';
import { noteOwnerSessionExpiry } from '../offlineSession';
import {
  actAs,
  EVENT_E,
  HOUR,
  installOfflineTestEnvironment,
  OWNER_A,
  uninstallOfflineTestEnvironment,
  type OfflineTestEnvironment,
} from './offlineTestUtils';
import type { CheckInPackResponse, SyncCheckInsResponse } from '../../types/api';

// Rewritten for the v2 store (D11): the v1 "wipe cleanly" and "clearing a pack wipes its outbox"
// expectations are superseded by ADR-multi-account 3.10.3 (pending check-ins leave only through
// three exits) and 3.10.8 (kiosk and "Remove offline pack" purge the attendee list only).

let env: OfflineTestEnvironment;

beforeEach(() => {
  env = installOfflineTestEnvironment();
  vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(true);
  actAs(OWNER_A);
  noteOwnerSessionExpiry(OWNER_A, 8 * 3600);
});

afterEach(() => {
  uninstallOfflineTestEnvironment();
  vi.restoreAllMocks();
});

function packAt(now: number, entries: CheckInPackResponse['entries'], overrides?: Partial<CheckInPackResponse['event']>) {
  return {
    event: {
      id: EVENT_E,
      title: 'Offline Workshop',
      starts_at: new Date(now - 30 * 60_000).toISOString(),
      ends_at: new Date(now + 2 * HOUR).toISOString(),
      check_in_opens_at: new Date(now - 150 * 60_000).toISOString(),
      check_in_closes_at: new Date(now + 2 * HOUR).toISOString(),
      sync_closes_at: new Date(now + 26 * HOUR).toISOString(),
      ...overrides,
    },
    generated_at: new Date(now).toISOString(),
    entries,
  } satisfies CheckInPackResponse;
}

describe('offlineCheckInStore', () => {
  it('encrypts the roster, verifies credentials against SHA-256 hashes offline, and queues one record per scan', async () => {
    const now = env.clock.wall;
    const ticketCode = '7A2F9C10BD63E08452AC';
    const hash = await sha256TicketCode(ticketCode);
    expect(hash).toMatch(/^[0-9a-f]{64}$/);

    const summary = await saveOfflinePack(
      packAt(now, [
        {
          ticket_code_hash: hash,
          participant_name: 'Nguyen Van A',
          masked_email: 'n***@example.test',
          affiliation: null,
          type: 'attendee',
          checked_in_at: null,
        },
      ]),
    );
    expect(summary.totalEntries).toBe(1);
    expect((await loadOfflinePack(EVENT_E))?.pack.entries[0]?.participant_name).toBe('Nguyen Van A');

    const ok = await verifyOfflineCredential(
      EVENT_E,
      { method: 'qr', qr_payload: `EH1:${ticketCode}` },
      { id: 'staff-1', name: 'Gate Staff' },
      now,
    );
    expect(ok).toMatchObject({ kind: 'verified', response: { result: 'checked_in', participant: { name: 'Nguyen Van A' } } });

    // A repeat scan finds the queued record and queues nothing new.
    const dup = await verifyOfflineCredential(
      EVENT_E,
      { method: 'manual', ticket_id: ticketCode },
      { id: 'staff-1', name: 'Gate Staff' },
      now + 5000,
    );
    expect(dup).toMatchObject({ kind: 'verified', response: { result: 'already_checked_in' } });
    expect(await countOwnPending(EVENT_E)).toBe(1);

    const [record] = await listOwnPending(EVENT_E);
    const report: SyncCheckInsResponse = {
      checked_in_count: 1,
      already_checked_in_count: 0,
      conflict_count: 0,
      results: [{ ticket_id: ticketCode, outcome: 'checked_in', reason: null, receipt: ok.kind === 'verified' ? ok.response : null }],
      summary: { checked_in_total: 1, checked_in_attendees: 1, checked_in_speakers: 0 },
    };
    const afterSync = await applySyncResults(EVENT_E, [record.entryId], report);
    expect(afterSync?.pendingSyncCount).toBe(0);
    expect(await countOwnPending(EVENT_E)).toBe(0);
    // The roster learned the checked-in time from the answer.
    expect((await loadOfflinePack(EVENT_E))?.pack.entries[0]?.checked_in_at).toBe(record.scannedAt);
  });

  it('refuses unknown tickets, closed check-in and a missing roster', async () => {
    const now = env.clock.wall;
    expect(
      await verifyOfflineCredential(EVENT_E, { method: 'manual', ticket_id: '7A2F9C10BD63E08452AC' }, { id: 's', name: 'S' }),
    ).toMatchObject({ kind: 'error', code: 'offline_pack_missing' });
    await saveOfflinePack(packAt(now, []));
    expect(
      await verifyOfflineCredential(EVENT_E, { method: 'manual', ticket_id: '7A2F9C10BD63E08452AC' }, { id: 's', name: 'S' }),
    ).toMatchObject({ kind: 'error', code: 'ticket_not_found' });
    expect(
      await verifyOfflineCredential(EVENT_E, { method: 'manual', ticket_id: '7A2F9C10BD63E08452AC' }, { id: 's', name: 'S' }, now + 3 * HOUR),
    ).toMatchObject({ kind: 'error', code: 'ended' });
    expect(await verifyOfflineCredential(EVENT_E, { method: 'qr', qr_payload: 'nope' }, { id: 's', name: 'S' })).toMatchObject({
      kind: 'error',
      code: 'invalid_qr_payload',
    });
  });

  it('purges the cached roster once check-in or its sync window has closed', async () => {
    const now = env.clock.wall;
    await saveOfflinePack(
      packAt(now, [], {
        check_in_closes_at: new Date(now - 1000).toISOString(),
      }),
    );
    expect(await loadOfflinePack(EVENT_E)).toBeNull();
    expect(env.data.get('rosters')?.size ?? 0).toBe(0);
  });

  it('searches the roster with masked email and affiliation, caps at 5, overlays queued scans, and "Remove offline pack" keeps pending records', async () => {
    const code1 = 'AAAABBBBCCCCDDDDEEEE';
    const hash1 = await sha256TicketCode(code1);
    const now = env.clock.wall;
    await saveOfflinePack(
      packAt(now, [
        {
          ticket_code_hash: hash1,
          participant_name: 'Nguyễn Gia Bảo',
          masked_email: 'n***@example.test',
          affiliation: 'DevOps · CloudCo',
          type: 'speaker',
          checked_in_at: null,
        },
        ...Array.from({ length: 6 }, (_, i) => ({
          ticket_code_hash: `${'0'.repeat(63)}${i}`,
          participant_name: `Nguyen Van Guest ${i}`,
          masked_email: 'g***@example.test',
          affiliation: null,
          type: 'attendee' as const,
          checked_in_at: null,
        })),
      ]),
    );

    expect(await searchOfflinePackGuests(EVENT_E, 'gi')).toEqual([]);
    const bao = await searchOfflinePackGuests(EVENT_E, 'gia bao');
    expect(bao).toHaveLength(1);
    expect(bao[0]).toMatchObject({ masked_email: 'n***@example.test', affiliation: 'DevOps · CloudCo', checked_in_at: null });
    expect(await searchOfflinePackGuests(EVENT_E, 'nguyen')).toHaveLength(5);

    await verifyOfflineCredential(EVENT_E, { method: 'qr', qr_payload: `EH1:${code1}` }, { id: 'staff-1', name: 'Gate Staff' }, now);
    expect((await searchOfflinePackGuests(EVENT_E, 'gia bao'))[0]?.checked_in_at).not.toBeNull();

    // "Remove offline pack" purges the attendee list only (ADR 3.10.4).
    await deleteOfflinePack(EVENT_E);
    expect(await loadOfflinePack(EVENT_E)).toBeNull();
    expect(await searchOfflinePackGuests(EVENT_E, 'gia bao')).toEqual([]);
    expect(await countOwnPending(EVENT_E)).toBe(1);
    expect(await getOfflinePackSummary(EVENT_E)).toMatchObject({ pendingSyncCount: 1, totalEntries: 0 });
  });
});
