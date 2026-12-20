/**
 * Owner-scoped sync of pending check-ins (ADR-multi-account 3.10.5) and the A1 error table:
 * errors are keyed on `errors.code`, and only answered entries leave the device.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  countOwnPending,
  listOwnPending,
  loadOfflinePack,
  saveOfflinePack,
  verifyOfflineCredential,
} from '../offlineCheckInStore';
import { noteOwnerSessionExpiry } from '../offlineSession';
import { syncOwnPendingCheckIns } from '../offlineSync';
import { syncLocalOfflineCheckIns } from '../luckyDrawApi';
import * as requestIdentity from '../requestIdentity';
import {
  actAs,
  checkedInReport,
  EVENT_E,
  EVENT_F,
  installOfflineServer,
  installOfflineTestEnvironment,
  jsonError,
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

const STAFF = { id: 'staff', name: 'Gate staff' };
const userA = makeTestUser(OWNER_A, 'Staff An');
let env: OfflineTestEnvironment;
let server: OfflineFakeServer;

async function seed(eventId: string, count: number, owner = OWNER_A): Promise<void> {
  actAs(owner);
  noteOwnerSessionExpiry(owner, 8 * 3600);
  await saveOfflinePack(await makePack(eventId, env.clock.wall));
  for (let index = 0; index < count; index += 1) {
    await verifyOfflineCredential(eventId, { method: 'manual', ticket_id: TICKET_CODES[index] }, STAFF);
  }
}

function failSyncWith(response: () => Response | Promise<Response>): void {
  server.responders.push((req) => (req.method === 'POST' && req.url.endsWith('/check-ins/sync') ? response() : undefined));
}

beforeEach(() => {
  env = installOfflineTestEnvironment();
  vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(true);
  server = installOfflineServer(env, userA);
});

afterEach(() => {
  uninstallOfflineTestEnvironment();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

describe('sync of the active owner\'s records', () => {
  it('sends one batch per event in scan order as the owner, and only answered entries leave', async () => {
    await seed(EVENT_E, 3);
    // The server answers only the first two entries.
    failSyncWith(async () => {
      const req = server.syncRequests().at(-1)!;
      const report = checkedInReport(req.body);
      return Response.json({ ...report, results: report.results.slice(0, 2) });
    });
    const run = await syncOwnPendingCheckIns();
    expect(run.events).toEqual([
      expect.objectContaining({ eventId: EVENT_E, sent: 3, answered: 2, error: null, remaining: 1 }),
    ]);
    const [request] = server.syncRequests();
    expect(request.headers.get('X-Account-Context')).toBe(OWNER_A);
    const sent = (request.body as { entries: Array<{ scanned_at: string }> }).entries.map((e) => Date.parse(e.scanned_at));
    expect(sent).toEqual([...sent].sort((a, b) => a - b));
    expect(await countOwnPending(EVENT_E)).toBe(1);
  });

  it('MA-T13-12: a lost response keeps everything; the retry\'s already_checked_in answers clear the records', async () => {
    await seed(EVENT_E, 2);
    // The server recorded the batch but the answer never arrived.
    failSyncWith(() => Promise.reject(new TypeError('Failed to fetch')));
    const lost = await syncOwnPendingCheckIns();
    expect(lost.events[0].error).toMatchObject({ kind: 'transient' });
    expect(await countOwnPending(EVENT_E)).toBe(2);

    server.responders = [
      (req) => {
        if (!(req.method === 'POST' && req.url.endsWith('/check-ins/sync'))) return undefined;
        const report = checkedInReport(req.body);
        return Response.json({
          ...report,
          checked_in_count: 0,
          already_checked_in_count: report.results.length,
          results: report.results.map((r) => ({ ...r, outcome: 'already_checked_in' })),
        });
      },
    ];
    const retry = await syncOwnPendingCheckIns();
    expect(retry.events[0]).toMatchObject({ answered: 2, remaining: 0, error: null });
    expect(retry.events[0].report?.already_checked_in_count).toBe(2);
  });

  it.each([
    ['5xx', () => jsonError(503, 'service_unavailable')],
    ['429', () => jsonError(429, 'rate_limited')],
    ['network error', () => Promise.reject(new TypeError('Failed to fetch'))],
  ])('MA-T13-12: %s keeps every record and schedules a retry with backoff', async (_name, answer) => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    await seed(EVENT_E, 2);
    failSyncWith(answer as () => Response | Promise<Response>);
    const run = await syncOwnPendingCheckIns();
    expect(run.events[0].error?.kind).toBe('transient');
    expect(await countOwnPending(EVENT_E)).toBe(2);

    server.responders = [];
    await vi.advanceTimersByTimeAsync(6_000);
    await vi.waitFor(async () => expect(await countOwnPending(EVENT_E)).toBe(0));
  });

  it('MA-T13-12: per-entry conflicts leave with their reasons in the report', async () => {
    await seed(EVENT_E, 2);
    failSyncWith(async () => {
      const report = checkedInReport(server.syncRequests().at(-1)!.body);
      report.results[1] = { ...report.results[1], outcome: 'conflict', reason: 'participation_ineligible', receipt: null };
      return Response.json({ ...report, checked_in_count: 1, conflict_count: 1 });
    });
    const run = await syncOwnPendingCheckIns();
    expect(run.events[0].remaining).toBe(0);
    expect(run.events[0].report?.results.map((r) => r.reason)).toEqual([null, 'participation_ineligible']);
  });

  it('MA-T13-19: two tabs queue for the same event; one sync reconciles both under the partition lock', async () => {
    await seed(EVENT_E, 2);
    const names: string[] = [];
    let held = Promise.resolve();
    Object.defineProperty(navigator, 'locks', {
      configurable: true,
      value: {
        request: (name: string, run: () => Promise<unknown>) => {
          names.push(name);
          const next = held.then(run);
          held = next.then(() => undefined, () => undefined);
          return next;
        },
      },
    });
    try {
      const [first, second] = await Promise.all([syncOwnPendingCheckIns(), syncOwnPendingCheckIns()]);
      expect(server.syncRequests()).toHaveLength(1);
      expect(first.events[0].answered + second.events[0].answered).toBeGreaterThanOrEqual(2);
      expect(names).toEqual([`fcaj-offline-sync:${OWNER_A}:${EVENT_E}`]);
      expect(await countOwnPending(EVENT_E)).toBe(0);
    } finally {
      Reflect.deleteProperty(navigator, 'locks');
    }
  });

  it('syncs nothing for another account, and nothing while signed out', async () => {
    await seed(EVENT_E, 2, OWNER_A);
    actAs(OWNER_B);
    expect((await syncOwnPendingCheckIns()).events).toEqual([]);
    expect(server.syncRequests()).toHaveLength(0);
    expect(pendingRecordsOf(env.data, OWNER_A)).toHaveLength(2);
  });
});

describe('A1: errors keyed on errors.code (MA-T13-24 V)', () => {
  it('401 stops, starts the transition and keeps the records', async () => {
    await seed(EVENT_E, 2);
    await seed(EVENT_F, 1);
    const report = vi.spyOn(requestIdentity, 'reportAccountContextMismatch');
    failSyncWith(() => jsonError(401, 'unauthorized'));
    const run = await syncOwnPendingCheckIns();
    expect(run.events).toHaveLength(1);
    expect(run.events[0].error?.kind).toBe('transition');
    expect(report).toHaveBeenCalledWith(401, expect.objectContaining({ error: 'unauthorized' }));
    expect(await countOwnPending()).toBe(3);
    expect(server.syncRequests()).toHaveLength(1);
  });

  it('409 account_context_mismatch stops and keeps the records', async () => {
    await seed(EVENT_E, 2);
    failSyncWith(() => jsonError(409, 'account_context_mismatch', { reason: 'identity_changed' }));
    const run = await syncOwnPendingCheckIns();
    expect(run.events[0].error?.kind).toBe('transition');
    expect(await countOwnPending(EVENT_E)).toBe(2);
  });

  it('409 check_in_window_closed from the sync endpoint ends that event\'s retention only', async () => {
    await seed(EVENT_E, 2);
    await seed(EVENT_F, 1);
    server.responders.push((req) =>
      req.method === 'POST' && req.url === `/api/v1/admin/events/${EVENT_E}/check-ins/sync`
        ? jsonError(409, 'check_in_window_closed')
        : undefined,
    );
    const info = vi.spyOn(console, 'info').mockImplementation(() => undefined);
    const run = await syncOwnPendingCheckIns();
    expect(run.events.find((e) => e.eventId === EVENT_E)?.error?.kind).toBe('window_closed');
    expect(await countOwnPending(EVENT_E)).toBe(0);
    expect(await countOwnPending(EVENT_F)).toBe(0);
    expect(info).toHaveBeenCalledWith(expect.stringMatching(/2 check-ins left this device/));
  });

  it('409 check_in_unavailable keeps the records and the roster', async () => {
    await seed(EVENT_E, 2);
    failSyncWith(() => jsonError(409, 'check_in_unavailable', { reason: 'cancelled' }));
    const run = await syncOwnPendingCheckIns();
    expect(run.events[0].error?.kind).toBe('unavailable');
    expect(await countOwnPending(EVENT_E)).toBe(2);
    expect(await loadOfflinePack(EVENT_E)).not.toBeNull();
  });

  it.each([403, 404])('%s purges the roster and keeps the records until their deadline', async (status) => {
    await seed(EVENT_E, 2);
    failSyncWith(() => jsonError(status, status === 403 ? 'forbidden' : 'not_found'));
    const run = await syncOwnPendingCheckIns();
    expect(run.events[0].error?.kind).toBe('access_lost');
    expect(await countOwnPending(EVENT_E)).toBe(2);
    expect(await loadOfflinePack(EVENT_E)).toBeNull();
  });

  it.each([400, 413])('%s keeps the records, reports the error, and does not retry by itself', async (status) => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    await seed(EVENT_E, 2);
    failSyncWith(() => jsonError(status, status === 400 ? 'validation_failed' : 'payload_too_large'));
    const run = await syncOwnPendingCheckIns();
    expect(run.events[0].error?.kind).toBe('failed');
    await vi.advanceTimersByTimeAsync(10 * 60_000);
    expect(server.syncRequests()).toHaveLength(1);
    expect(await countOwnPending(EVENT_E)).toBe(2);
  });

  it('offline: nothing is sent and everything stays', async () => {
    await seed(EVENT_E, 2);
    vi.spyOn(navigator, 'onLine', 'get').mockReturnValue(false);
    const run = await syncOwnPendingCheckIns();
    expect(run.events[0].error?.kind).toBe('offline');
    expect(server.syncRequests()).toHaveLength(0);
    expect(await listOwnPending(EVENT_E)).toHaveLength(2);
  });
});

describe('lucky-draw pages', () => {
  it('syncLocalOfflineCheckIns delegates to the owner-scoped sync and rethrows its error', async () => {
    await seed(EVENT_E, 2);
    await seed(EVENT_F, 1);
    actAs(OWNER_A);
    const done = await syncLocalOfflineCheckIns(EVENT_E);
    expect(done.syncedCount).toBe(2);
    expect(done.summary).toMatchObject({ eventId: EVENT_E, pendingSyncCount: 0 });
    // Only the requested event was sent.
    expect(server.syncRequests().map((r) => r.url)).toEqual([`/api/v1/admin/events/${EVENT_E}/check-ins/sync`]);

    failSyncWith(() => jsonError(403, 'forbidden'));
    await expect(syncLocalOfflineCheckIns(EVENT_F)).rejects.toMatchObject({ status: 403 });
    expect(await countOwnPending(EVENT_F)).toBe(1);
  });
});

describe('MA-T11-11: client logs carry counts only', () => {
  it('never logs a ticket code, its hash or an attendee name', async () => {
    const lines: string[] = [];
    for (const method of ['log', 'info', 'warn', 'error', 'debug'] as const) {
      vi.spyOn(console, method).mockImplementation((...args: unknown[]) => {
        lines.push(args.map((a) => (typeof a === 'string' ? a : JSON.stringify(a))).join(' '));
      });
    }
    await seed(EVENT_E, 3);
    // A damaged record (quarantine), a window-closed answer, and a transient failure.
    const pending = env.data.get('pending')!;
    const [firstKey, firstValue] = Array.from(pending.entries())[0];
    pending.set(firstKey, { ...(firstValue as object), ciphertext: new ArrayBuffer(16) });
    failSyncWith(() => jsonError(503, 'service_unavailable'));
    await syncOwnPendingCheckIns();
    server.responders = [(req) => (req.url.endsWith('/check-ins/sync') ? jsonError(409, 'check_in_window_closed') : undefined)];
    await syncOwnPendingCheckIns();

    const pack = await makePack(EVENT_E, env.clock.wall);
    const secrets = [...TICKET_CODES, ...pack.entries.map((e) => e.ticket_code_hash), 'Tran Thi B', 'Nguyen Van C'];
    expect(lines.length).toBeGreaterThan(0);
    for (const line of lines) {
      for (const secret of secrets) expect(line).not.toContain(secret);
    }
  });
});
