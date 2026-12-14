import { afterEach, describe, expect, it } from 'vitest';
import {
  applyOfflineSyncOutcome,
  clearEventOfflinePack,
  clearOfflineCheckInState,
  loadOfflineOutbox,
  loadOfflinePack,
  saveOfflinePack,
  searchOfflinePackGuests,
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
          masked_email: 'n***@example.test',
          affiliation: null,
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

  it('encrypts pack entries with masked_email/affiliation, caps offline search at 5, overlays outbox, and clears cleanly', async () => {
    const code1 = 'AAAABBBBCCCCDDDDEEEE';
    const hash1 = await sha256TicketCode(code1);

    const now = Date.now();
    const pack: CheckInPackResponse = {
      event: {
        id: 'ev-kiosk-1',
        title: 'Offline Kiosk Test Event',
        starts_at: new Date(now - 30 * 60_000).toISOString(),
        ends_at: new Date(now + 2 * 3600_000).toISOString(),
        check_in_opens_at: new Date(now - 2.5 * 3600_000).toISOString(),
        check_in_closes_at: new Date(now + 2 * 3600_000).toISOString(),
        sync_closes_at: new Date(now + 24 * 3600_000).toISOString(),
      },
      generated_at: new Date(now).toISOString(),
      entries: [
        {
          ticket_code_hash: hash1,
          participant_name: 'Nguyễn Gia Bảo',
          masked_email: 'n***@example.test',
          affiliation: 'DevOps · CloudCo',
          type: 'speaker',
          checked_in_at: null,
        },
        ...Array.from({ length: 6 }, (_, i) => ({
          ticket_code_hash: `hash-guest-${i}`,
          participant_name: `Nguyen Van Guest ${i}`,
          masked_email: 'g***@example.test',
          affiliation: null,
          type: 'attendee' as const,
          checked_in_at: null,
        })),
      ],
    };

    await saveOfflinePack(pack);
    const loaded = await loadOfflinePack('ev-kiosk-1', now);
    expect(loaded?.pack.entries[0]?.masked_email).toBe('n***@example.test');

    // Rejects queries shorter than 3 characters.
    expect(await searchOfflinePackGuests('ev-kiosk-1', 'gi', now)).toEqual([]);

    // Vietnamese-folded search matches accented participant name cleanly.
    const baoMatches = await searchOfflinePackGuests('ev-kiosk-1', 'gia bao', now);
    expect(baoMatches).toHaveLength(1);
    expect(baoMatches[0]?.masked_email).toBe('n***@example.test');
    expect(baoMatches[0]?.affiliation).toBe('DevOps · CloudCo');
    expect(baoMatches[0]?.checked_in_at).toBeNull();

    // Caps search results at max 5 matches.
    const capped = await searchOfflinePackGuests('ev-kiosk-1', 'nguyen', now);
    expect(capped).toHaveLength(5);

    // Offline scan updates search result checked_in_at from queued outbox.
    const verified = await verifyOfflineCredential(
      'ev-kiosk-1',
      { method: 'qr', qr_payload: `EH1:${code1}` },
      { id: 'staff-1', name: 'Gate Staff' },
      now,
    );
    expect(verified.kind).toBe('verified');

    const baoAfterScan = await searchOfflinePackGuests('ev-kiosk-1', 'gia bao', now);
    expect(baoAfterScan[0]?.checked_in_at).not.toBeNull();

    // Clearing single-event pack wipes both pack and queued outbox.
    await clearEventOfflinePack('ev-kiosk-1');
    expect(await loadOfflinePack('ev-kiosk-1', now)).toBeNull();
    expect(await searchOfflinePackGuests('ev-kiosk-1', 'gia bao', now)).toEqual([]);
  });
});
