import { afterEach, describe, expect, it } from 'vitest';
import {
  applyOfflineSyncOutcome,
  clearOfflineCheckInState,
  loadOfflineOutbox,
  loadOfflinePack,
  saveOfflinePack,
  sha256TicketCode,
  verifyOfflineCredential,
} from '../offlineCheckInStore';
import type { CheckInPackResponse, SyncCheckInsResponse } from '../../types/api';

afterEach(async () => {
  await clearOfflineCheckInState();
});

describe('offlineCheckInStore', () => {
  it('encrypts pack & outbox, verifies credentials against SHA-256 hashes offline, and wipes cleanly', async () => {
    const now = Date.now();
    const ticketCode = '7A2F9C10BD63E08452AC';
    const hash = await sha256TicketCode(ticketCode);
    expect(hash).toMatch(/^[0-9a-f]{64}$/);

    const pack: CheckInPackResponse = {
      event: {
        id: 'ev-pack-1',
        title: 'Offline Workshop',
        starts_at: new Date(now - 30 * 60_000).toISOString(),
        ends_at: new Date(now + 2 * 3600_000).toISOString(),
        check_in_opens_at: new Date(now - 150 * 60_000).toISOString(),
        check_in_closes_at: new Date(now + 2 * 3600_000).toISOString(),
        sync_closes_at: new Date(now + 26 * 3600_000).toISOString(),
      },
      generated_at: new Date(now).toISOString(),
      entries: [
        {
          ticket_code_hash: hash,
          participant_name: 'Nguyen Van A',
          type: 'attendee',
          checked_in_at: null,
        },
      ],
    };

    const summary = await saveOfflinePack(pack);
    expect(summary.totalEntries).toBe(1);

    const loaded = await loadOfflinePack('ev-pack-1', now);
    expect(loaded?.pack.entries[0]?.participant_name).toBe('Nguyen Van A');

    const ok = await verifyOfflineCredential(
      'ev-pack-1',
      { method: 'qr', qr_payload: `EH1:${ticketCode}` },
      { id: 'staff-1', name: 'Gate Staff' },
      now,
    );
    expect(ok.kind).toBe('verified');
    if (ok.kind === 'verified') {
      expect(ok.response.result).toBe('checked_in');
      expect(ok.response.participant.name).toBe('Nguyen Van A');
    }

    // Repeat offline scan detects local queued check-in
    const dup = await verifyOfflineCredential(
      'ev-pack-1',
      { method: 'manual', ticket_id: ticketCode },
      { id: 'staff-1', name: 'Gate Staff' },
      now + 5000,
    );
    expect(dup.kind).toBe('verified');
    if (dup.kind === 'verified') {
      expect(dup.response.result).toBe('already_checked_in');
    }

    expect(await loadOfflineOutbox('ev-pack-1')).toHaveLength(1);

    const syncResp: SyncCheckInsResponse = {
      checked_in_count: 1,
      already_checked_in_count: 0,
      conflict_count: 0,
      results: [
        {
          ticket_id: ticketCode,
          outcome: 'checked_in',
          reason: null,
          receipt: ok.kind === 'verified' ? ok.response : null,
        },
      ],
      summary: {
        checked_in_total: 1,
        checked_in_attendees: 1,
        checked_in_speakers: 0,
      },
    };
    const afterSync = await applyOfflineSyncOutcome('ev-pack-1', 1, syncResp);
    expect(afterSync?.pendingSyncCount).toBe(0);
    expect(await loadOfflineOutbox('ev-pack-1')).toHaveLength(0);

    await clearOfflineCheckInState();
    expect(await loadOfflinePack('ev-pack-1', now)).toBeNull();
  });

  it('expires cached pack automatically once sync_closes_at has passed', async () => {
    const past = Date.now() - 3600_000;
    await saveOfflinePack({
      event: {
        id: 'ev-expired',
        title: 'Expired Pack Event',
        starts_at: new Date(past - 4 * 3600_000).toISOString(),
        ends_at: new Date(past - 2 * 3600_000).toISOString(),
        check_in_opens_at: new Date(past - 6 * 3600_000).toISOString(),
        check_in_closes_at: new Date(past - 2 * 3600_000).toISOString(),
        sync_closes_at: new Date(past - 1000).toISOString(),
      },
      generated_at: new Date(past - 3 * 3600_000).toISOString(),
      entries: [],
    });

    expect(await loadOfflinePack('ev-expired', Date.now())).toBeNull();
  });
});
